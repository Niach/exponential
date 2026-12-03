//! Build a history index over a data dir into a separate file and print
//! COUNTS ONLY (never content): the PR proof for #EXP-2340.
//!
//! cargo run -p history-index --example build_index -- <data_dir> <out.sqlite> [probe ...]
//!
//! Read-only on the data dir: no cap is enforced, nothing is deleted.

use std::time::Instant;

use history_index::{HistoryIndex, Tailer};

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(data_dir), Some(out)) = (args.next(), args.next()) else {
        eprintln!("usage: build_index <data_dir> <out.sqlite> [probe ...]");
        std::process::exit(2);
    };
    let probes: Vec<String> = args.collect();
    let data_dir = std::path::PathBuf::from(data_dir);
    let out = std::path::PathBuf::from(out);
    let started = Instant::now();
    let mut tailer = Tailer::with_index(&data_dir, HistoryIndex::open(&out).expect("open index"));
    tailer.budget = 1 << 30;
    let (mut passes, mut bytes, mut rows, mut errors) = (0u64, 0u64, 0u64, 0u64);
    loop {
        let pass = tailer.pass();
        passes += 1;
        bytes += pass.bytes;
        rows += pass.rows;
        errors += pass.errors;
        if !pass.pending {
            break;
        }
    }
    let build_secs = started.elapsed().as_secs_f64();
    // An incremental pass over an up-to-date store.
    let again = Instant::now();
    let idle = tailer.pass();
    let idle_ms = again.elapsed().as_millis();
    let counts = tailer.index.counts().expect("counts");
    let index_bytes: u64 = ["", "-wal", "-shm"]
        .iter()
        .filter_map(|suffix| std::fs::metadata(format!("{}{suffix}", out.display())).ok())
        .map(|m| m.len())
        .sum();
    let probes: Vec<serde_json::Value> = probes
        .iter()
        .map(|probe| {
            let at = Instant::now();
            let hits = tailer.index.search(probe, 50).expect("search").len();
            serde_json::json!({"hits": hits, "ms": at.elapsed().as_millis()})
        })
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "passes": passes,
            "rawBytesRead": bytes,
            "rowsWritten": rows,
            "errors": errors,
            "buildSecs": (build_secs * 10.0).round() / 10.0,
            "idlePassMs": idle_ms,
            "idlePassRows": idle.rows,
            "indexBytes": index_bytes,
            "indexPercentOfRaw": if bytes > 0 { (index_bytes as f64 / bytes as f64 * 1000.0).round() / 10.0 } else { 0.0 },
            "counts": counts,
            // Masks applied per rule (counts only).
            "masked": tailer.stats.masked,
            "probes": probes,
        }))
        .unwrap()
    );
}
