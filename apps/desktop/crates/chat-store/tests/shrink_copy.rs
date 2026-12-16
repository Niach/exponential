//! #EXP-2803: one maintenance pass over a COPY of a real store (never the
//! live one), reporting sizes and how long the steps held the write gate.
//! Ignored by default:
//!
//! `CHAT_STORE_COPY=/path/to/copy.sqlite CHAT_STORE_ELIGIBLE=dev1,dev2 cargo test -p chat-store --release --test shrink_copy -- --ignored --nocapture`

use std::time::Instant;

use chat_store::sqlite::{Maintenance, SqliteStore};

#[test]
#[ignore]
fn one_pass_over_a_copy() {
    let Ok(path) = std::env::var("CHAT_STORE_COPY") else { return };
    let path = std::path::PathBuf::from(path);
    let eligible: Vec<String> =
        std::env::var("CHAT_STORE_ELIGIBLE").unwrap_or_default().split(',').filter(|d| !d.is_empty()).map(String::from).collect();
    let started = Instant::now();
    let store = SqliteStore::open(&path).unwrap();
    println!("open: {} ms, file {} MB, live {} MB", started.elapsed().as_millis(), store.file_bytes().unwrap() >> 20, store.live_bytes().unwrap() >> 20);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let plan = Maintenance { now_ms: now, window_days: None, cap_bytes: Some(chat_store::DESKTOP_CAP_BYTES), eligible_devices: eligible };
    // Meanwhile a reader and a writer, as the app has them: the longest each waited.
    let store = std::sync::Arc::new(store);
    let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let probe = |write: bool| {
        let (store, running) = (std::sync::Arc::clone(&store), std::sync::Arc::clone(&running));
        let origin = Instant::now();
        std::thread::spawn(move || {
            let mut worst = 0u128;
            let mut seq = 1u64 << 40;
            while running.load(std::sync::atomic::Ordering::SeqCst) {
                let at = Instant::now();
                if write {
                    seq += 1;
                    let event = chat_store::StoredEvent {
                        root_id: "probe".into(),
                        session_id: "probe".into(),
                        device_id: "probe".into(),
                        seq,
                        stored_at: 0,
                        event: serde_json::json!({ "kind": "narration", "text": "probe" }),
                    };
                    store.put_events([&event]).unwrap();
                } else {
                    store.search_chat("probe", "probe", 10).unwrap();
                }
                let waited = at.elapsed().as_millis();
                if waited > 2000 {
                    println!("{} waited {waited} ms at {} s", if write { "write" } else { "read" }, origin.elapsed().as_secs());
                }
                worst = worst.max(waited);
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            worst
        })
    };
    let (reader, writer) = (probe(false), probe(true));
    let started = Instant::now();
    let done = store.maintain(&plan, &|| false).unwrap();
    println!("pass: {} s, {done:?}", started.elapsed().as_secs());
    for (step, ms, held) in &done.steps {
        println!("  {step}: {} s, longest hold {held} ms", ms / 1000);
    }
    running.store(false, std::sync::atomic::Ordering::SeqCst);
    println!("longest read wait {} ms, longest write wait {} ms", reader.join().unwrap(), writer.join().unwrap());
    store.forget_session("probe").unwrap();
    println!("file {} MB, live {} MB", store.file_bytes().unwrap() >> 20, store.live_bytes().unwrap() >> 20);
    let started = Instant::now();
    let hits = store.search_all("wombat", 50).unwrap();
    println!("search_all: {} ms, {} chats", started.elapsed().as_millis(), hits.total);
}
