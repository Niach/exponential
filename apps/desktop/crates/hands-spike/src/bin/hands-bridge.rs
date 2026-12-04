//! The head's side: a stdio MCP server for claude that forwards every
//! request to the hands over `exp/enet/mcp/1`, one QUIC stream each.
//!
//! `hands-bridge --ticket <ticket|file> --key <file> [--log <file>] [--relay-only]`
//!
//! A call while the hands are unreachable fails fast with `hands_offline`;
//! the next call re-dials.

use std::{io::Write, path::PathBuf, sync::Arc, time::Instant};

use enet_core::Node;
use hands_spike::{dial, head_config, load_identity, path_name, read_ticket, round_trip, ticket_peer};
use iroh::endpoint::Connection;
use serde_json::{json, Value};
use tokio::{io::AsyncBufReadExt, sync::Mutex};

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let (mut ticket, mut key, mut log, mut relay_only) = (None, None, None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--ticket" => ticket = args.next(),
            "--key" => key = args.next().map(PathBuf::from),
            "--log" => log = args.next().map(PathBuf::from),
            "--relay-only" => relay_only = true,
            other => panic!("unknown arg {other}"),
        }
    }
    let ticket = read_ticket(&ticket.expect("--ticket"));
    let peer = ticket_peer(&ticket);
    let node = Arc::new(Node::start(head_config(relay_only), load_identity(&key.expect("--key"))).await.expect("node starts"));
    node.add_ticket(&ticket);
    let log = Arc::new(std::sync::Mutex::new(log.map(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).expect("log file"))));
    let conn: Arc<Mutex<Option<Connection>>> = Arc::new(Mutex::new(None));
    let stdout = Arc::new(std::sync::Mutex::new(std::io::stdout()));
    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        // Notifications and answers to server requests: not forwarded (spike).
        if msg.get("id").is_none() || msg.get("method").is_none() {
            continue;
        }
        let (node, conn, stdout, log) = (node.clone(), conn.clone(), stdout.clone(), log.clone());
        tokio::spawn(async move {
            let started = Instant::now();
            let id = msg["id"].clone();
            let label = match msg.get("params").and_then(|p| p.get("name")).and_then(Value::as_str) {
                Some(tool) => format!("{} {tool}", msg["method"].as_str().unwrap_or("")),
                None => msg["method"].as_str().unwrap_or("").to_string(),
            };
            let live = {
                let mut guard = conn.lock().await;
                match guard.as_ref().filter(|c| c.close_reason().is_none()) {
                    Some(c) => Ok(c.clone()),
                    None => match dial(&node, peer).await {
                        Ok(c) => {
                            *guard = Some(c.clone());
                            Ok(c)
                        }
                        Err(e) => Err(e),
                    },
                }
            };
            let answer = match live {
                Ok(c) => round_trip(&c, line.as_bytes()).await,
                Err(e) => Err(e),
            };
            let out = match answer {
                Ok(bytes) => String::from_utf8_lossy(&bytes).to_string(),
                Err(e) => {
                    *conn.lock().await = None;
                    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": e } }).to_string()
                }
            };
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            if let Some(f) = log.lock().unwrap().as_mut() {
                let _ = writeln!(f, "{} {label} {ms:.1}ms path={} bytes={}", chrono_now(), path_name(&node, &peer), out.len());
            }
            let mut stdout = stdout.lock().unwrap();
            let _ = writeln!(stdout, "{out}");
            let _ = stdout.flush();
        });
    }
}

fn chrono_now() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    format!("{}.{:03}", t.as_secs(), t.subsec_millis())
}
