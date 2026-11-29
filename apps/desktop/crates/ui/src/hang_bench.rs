//! #PERF-19..22: the main thread's share of what the hang watchdog still
//! names on 0.14.183–186, on a REAL account's store (a copy of an install's
//! `sync-v2.sqlite`), the whole `Shell` open on a session (the rail beside
//! the session dock) and the session pickup planning every pass (dry: no
//! step runs). Every shape's delta replays through the real sync path
//! (`sync.apply(<shape>)` and the observers it wakes) and draws its frame;
//! the watched spans' INCLUSIVE main-thread time is printed per phase.
//!
//! ```sh
//! LOGS_REAL_DB=/copy/sync-v2.sqlite LOGS_REAL_DATA=/copy/data \
//! LOGS_REAL_ACCOUNT=<accounts.json id> LOGS_REAL_SCREEN=chat:<root id> \
//! EXP_SKIP_ONBOARDING=1 \
//! cargo test -p ui --release --lib hang_bench -- --ignored --nocapture
//! ```

use std::time::{Duration, Instant};

use gpui::{px, size, AnyWindowHandle, AppContext as _, HeadlessAppContext, Window};

use crate::real_data_bench::{recent_ids, wait_hydrated};
use crate::shell_bench::headless;
use crate::transcript_bench::percentile;

const WATCH: &[&str] = &[
    "sync.apply",
    "app_icon.",
    "talk.",
    "pickup.",
    "rail.",
    "chat_rows.",
    "needs_you.",
    "steer.dock",
    "steer.conversation_cards",
    "dock.",
    "composer.",
    "cards.",
    "render(RailView)",
    "render(SteerSessionView)",
];

fn frame(window: AnyWindowHandle, cx: &mut HeadlessAppContext) -> f64 {
    let started = Instant::now();
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).expect("a frame draws");
    started.elapsed().as_secs_f64() * 1000.
}

fn stats(ms: &[f64]) -> String {
    let mut ms = ms.to_vec();
    ms.sort_by(f64::total_cmp);
    format!("p50 {:7.2} ms · p95 {:7.2} ms · max {:7.2} ms", percentile(&ms, 0.5), percentile(&ms, 0.95), percentile(&ms, 1.0))
}

#[test]
#[ignore = "a release bench on a real store: run with --ignored --nocapture"]
fn hang_bench() {
    let (Some(db), Some(data), Some(account)) = (std::env::var_os("LOGS_REAL_DB"), std::env::var_os("LOGS_REAL_DATA"), std::env::var("LOGS_REAL_ACCOUNT").ok()) else {
        eprintln!("[hang] LOGS_REAL_DB / LOGS_REAL_DATA / LOGS_REAL_ACCOUNT unset: skipped");
        return;
    };
    let db = std::path::PathBuf::from(db);
    let data = std::path::PathBuf::from(data);
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let mut cx = headless();
    let (changes, rx) = flume::unbounded::<(String, Vec<String>)>();
    cx.update(|cx| {
        crate::init(cx);
        cx.set_global(crate::AuthContext { auth: api::AuthStore::load(data.clone()), client: std::sync::Arc::new(api::AuthClient::new()), data_dir: data.clone() });
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        sync::Store::global(cx).clone().connect_local(&account, &db, rx, cx).expect("the store hydrates");
        // The pickup on this install's device id: it hosts the account's
        // sessions; a pass plans and runs nothing.
        crate::session_pickup::PASS_DRY.with(|dry| dry.set(true));
        crate::session_pickup::install(cx);
    });
    wait_hydrated(&mut cx);
    let handle = cx
        .open_window(size(px(1600.), px(1000.)), |window: &mut Window, cx| {
            let shell = cx.new(|cx| crate::Shell::new(0, window, cx));
            cx.new(|cx| gpui_component::Root::new(shell, window, cx))
        })
        .expect("a headless window");
    let window: AnyWindowHandle = handle.into();
    cx.update_window(window, |_, window, _| window.activate_window()).unwrap();
    frame(window, &mut cx);
    cx.run_until_parked();
    if let Some(spec) = std::env::var("LOGS_REAL_SCREEN").ok() {
        let screen = crate::navigation::parse_dev_screen(&spec).expect("a dev screen");
        cx.update_window(window, |_, window, cx| crate::navigation::navigate_from_rail(window, cx, screen)).unwrap();
    }
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(50));
        cx.run_until_parked();
        frame(window, &mut cx);
    }
    println!("[hang] boot: {}", spans.watched(WATCH));
    spans.reset();

    // A whole redraw: every view renders (what a theme, focus or window
    // change costs, and the dock's every-frame share).
    let mut redraws = Vec::new();
    for _ in 0..10 {
        let started = Instant::now();
        cx.update_window(window, |_, window, _| window.refresh()).unwrap();
        frame(window, &mut cx);
        cx.run_until_parked();
        redraws.push(started.elapsed().as_secs_f64() * 1e3);
    }
    println!("[hang] redraw ×10: {} · {}", stats(&redraws), spans.watched(WATCH));
    spans.reset();

    crate::duty_cycle::enable_for_test(true);
    let shapes: &[(&str, &str)] = &[
        ("sessions", "updated_at"),
        ("messages", "created_at"),
        ("agents", "updated_at"),
        ("devices", "updated_at"),
        ("pull_requests", "updated_at"),
        ("events", "created_at"),
        ("issues", "updated_at"),
        ("issue_statuses", "updated_at"),
        ("users", "updated_at"),
    ];
    for (shape, order) in shapes {
        let ids = recent_ids(&db, shape, order, 3);
        let mut times = Vec::new();
        for _ in 0..10 {
            let started = Instant::now();
            changes.send((shape.to_string(), ids.clone())).unwrap();
            cx.run_until_parked();
            frame(window, &mut cx);
            cx.run_until_parked();
            times.push(started.elapsed().as_secs_f64() * 1e3);
            cx.advance_clock(Duration::from_millis(400));
            cx.run_until_parked();
        }
        println!("[hang] {shape:15} delta + frame ×10: {} · {}", stats(&times), spans.watched(WATCH));
        println!("[hang] {shape:15} self time: {}", spans.top(8));
        println!("[hang] {shape:15} under sync.apply: {}", spans.under_apply());
        spans.reset();
    }
    std::mem::forget(cx);
}
