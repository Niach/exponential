//! Latency bench against the hands.
//!
//! `hands-bench --ticket <ticket|file> --key <file> [--relay-only] [--n 100] [--setups 20] [--no-shots]`
//!
//! Prints one JSON object: connection setups (time to relay-home, dial,
//! first ping; the path at the first ping and when it went direct), then
//! p50/p95 over `n` calls each of ping, shell_run echo and
//! computer_screenshot (WebP bytes, the hands' own time).

use std::time::{Duration, Instant};

use enet_core::{EndpointId, Node};
use hands_spike::{dial, head_config, load_identity, path_name, read_ticket, round_trip, ticket_peer};
use iroh::endpoint::Connection;
use serde_json::{json, Value};

fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 100_000.0).round() / 100.0
}

fn stats(mut v: Vec<f64>) -> Value {
    if v.is_empty() {
        return json!(null);
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pick = |q: f64| v[((v.len() as f64 - 1.0) * q).round() as usize];
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    json!({ "n": v.len(), "min": v[0], "p50": pick(0.5), "p95": pick(0.95), "max": v[v.len() - 1], "mean": (mean * 100.0).round() / 100.0 })
}

async fn rpc(conn: &Connection, id: u64, method: &str, params: Value) -> Result<(Value, Duration, usize), String> {
    let req = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string();
    let t = Instant::now();
    let bytes = round_trip(conn, req.as_bytes()).await?;
    let took = t.elapsed();
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if v.get("error").is_some() || v["result"]["isError"] == json!(true) {
        return Err(format!("{method}: {v}"));
    }
    Ok((v, took, bytes.len()))
}

async fn wait_direct(node: &Node, peer: &EndpointId, within: Duration) -> Option<f64> {
    let t = Instant::now();
    while t.elapsed() < within {
        if path_name(node, peer) == "direct" {
            return Some(ms(t.elapsed()));
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    None
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let (mut ticket, mut key, mut relay_only, mut n, mut setups, mut shots) = (None, None, false, 100usize, 20usize, true);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--ticket" => ticket = args.next(),
            "--key" => key = args.next(),
            "--relay-only" => relay_only = true,
            "--n" => n = args.next().unwrap().parse().unwrap(),
            "--setups" => setups = args.next().unwrap().parse().unwrap(),
            "--no-shots" => shots = false,
            other => panic!("unknown arg {other}"),
        }
    }
    let ticket = read_ticket(&ticket.expect("--ticket"));
    let peer = ticket_peer(&ticket);
    let identity = load_identity(std::path::Path::new(&key.expect("--key")));

    // --- connection setups: a fresh endpoint each time -------------------
    let mut rows = Vec::new();
    for i in 0..setups {
        let t0 = Instant::now();
        let node = Node::start(head_config(relay_only), identity.clone()).await.expect("node starts");
        let started = t0.elapsed();
        node.online(Duration::from_secs(20)).await.expect("relay connection");
        let online = t0.elapsed();
        node.add_ticket(&ticket);
        let t1 = Instant::now();
        let conn = match dial(&node, peer).await {
            Ok(c) => c,
            Err(e) => {
                rows.push(json!({ "i": i, "error": e }));
                node.shutdown().await.ok();
                continue;
            }
        };
        let dialed = t1.elapsed();
        let first = rpc(&conn, 1, "ping", json!({})).await.map(|r| r.1);
        let to_first = t1.elapsed();
        let path_first = path_name(&node, &peer);
        let direct_after = if relay_only { None } else { wait_direct(&node, &peer, Duration::from_secs(5)).await };
        rows.push(json!({
            "i": i, "bindMs": ms(started), "homeRelayMs": ms(online), "dialMs": ms(dialed),
            "firstPingMs": first.map(ms).ok(), "dialToFirstAnswerMs": ms(to_first),
            "pathAtFirstAnswer": path_first, "directAfterMs": direct_after,
        }));
        eprintln!("setup {i}: {}", rows.last().unwrap());
        conn.close(0u32.into(), b"bench");
        node.shutdown().await.ok();
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let pick = |k: &str| rows.iter().filter_map(|r| r[k].as_f64()).collect::<Vec<_>>();
    let ok = rows.iter().filter(|r| r.get("error").is_none()).count();
    let direct_first = rows.iter().filter(|r| r["pathAtFirstAnswer"] == "direct").count();
    let direct_5s = rows.iter().filter(|r| r["directAfterMs"].is_number()).count();
    let setup = json!({
        "setups": setups, "ok": ok, "directAtFirstAnswer": direct_first, "directWithin5s": direct_5s,
        "dialMs": stats(pick("dialMs")), "dialToFirstAnswerMs": stats(pick("dialToFirstAnswerMs")),
        "homeRelayMs": stats(pick("homeRelayMs")), "directAfterMs": stats(pick("directAfterMs")), "rows": rows,
    });

    // --- round trips on one warm connection -------------------------------
    let node = Node::start(head_config(relay_only), identity.clone()).await.expect("node starts");
    node.online(Duration::from_secs(20)).await.expect("relay connection");
    node.add_ticket(&ticket);
    let conn = dial(&node, peer).await.expect("dial");
    if !relay_only {
        wait_direct(&node, &peer, Duration::from_secs(5)).await;
    }
    let mut id = 10u64;
    for _ in 0..5 {
        id += 1;
        rpc(&conn, id, "ping", json!({})).await.expect("warm-up");
    }
    let mut out = json!({ "relayOnly": relay_only, "setup": setup });
    let mut paths = std::collections::BTreeMap::<&str, usize>::new();
    let cases: Vec<(&str, &str, Value)> = {
        let mut c = vec![
            ("noop_ping", "ping", json!({})),
            ("shell_run_echo", "tools/call", json!({ "name": "shell_run", "arguments": { "cmd": "echo hi" } })),
        ];
        if shots {
            c.push(("computer_screenshot", "tools/call", json!({ "name": "computer_screenshot", "arguments": {} })));
        }
        c
    };
    for (label, method, params) in cases {
        let (mut rtt, mut hands_ms, mut sizes, mut errors) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for _ in 0..n {
            id += 1;
            match rpc(&conn, id, method, params.clone()).await {
                Ok((v, took, bytes)) => {
                    rtt.push(ms(took));
                    if let Some(h) = v["result"]["_meta"]["handsMs"].as_f64() {
                        hands_ms.push((h * 100.0).round() / 100.0);
                    }
                    if let Some(img) = v["result"]["content"].as_array().and_then(|c| c.iter().find(|x| x["type"] == "image")) {
                        sizes.push(img["data"].as_str().map(|d| d.len() as f64 * 3.0 / 4.0 / 1024.0).unwrap_or(0.0));
                    }
                    let _ = bytes;
                }
                Err(e) => errors.push(e),
            }
            *paths.entry(path_name(&node, &peer)).or_default() += 1;
        }
        out[label] = json!({ "rttMs": stats(rtt), "handsMs": stats(hands_ms), "webpKB": stats(sizes), "errors": errors.len(), "firstError": errors.first() });
        eprintln!("{label}: {}", out[label]["rttMs"]);
    }
    out["pathPerCall"] = json!(paths);
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
    conn.close(0u32.into(), b"bench");
    node.shutdown().await.ok();
}
