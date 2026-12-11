//! #EXP-2652 (GlitchTip DESKTOP-4P: "Main thread hung 3.1 s" in
//! `frame.prepaint > render(RepoPage)`): the Repository page of a
//! Danny-sized repository, on the lag bench's account (the whole `Shell`,
//! headless, 1600×1000): ~4,000 PRs (~160 open, stacked), 6,000 CI runs
//! with 156,000 jobs, 2,500 branches. Per tab: a render with nothing
//! changed (a frame the window asked for) and a CI row write (what a
//! running pipeline streams) with its frame; the spans name the page's
//! render, its data and its tree build.
//!
//! ```sh
//! cargo test -p ui --release --lib repo_page_bench -- --ignored --nocapture
//! ```

use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, HeadlessAppContext};
use serde_json::{json, Value};

use crate::lag_bench::{at, drain, frame, open_shell, seed_rows, seed_shapes_of, stats, summary, ROOTS, RUNS};

const REPO: &str = "repo0-0";
const PRS: usize = 4_000;
const RUNS_BIG: usize = 6_000;
const JOBS: usize = 26;
const BRANCHES: usize = 2_500;
const PIPELINES: [&str; 6] = ["test", "build", "ecode lint", "ecode typecheck", "release", "shots"];

fn big_run(r: usize, state: &str) -> Value {
    let pr = r % PRS;
    let branch = r % 5 == 0;
    json!({
        "id": format!("big-run{r}"), "team_id": "t0", "repository_id": REPO, "number": 100_000 + r, "name": PIPELINES[r % PIPELINES.len()],
        "sha": format!("{:040x}", r * 104_729), "ref": if branch { "refs/heads/master".to_string() } else { format!("refs/heads/exp/big-{pr}") },
        "trigger": if branch { "push" } else { "pull_request" }, "pull_request_id": if branch { Value::Null } else { json!(format!("big-pr{pr}")) },
        "state": state, "created_by_user_id": "u1", "started_at": at(r), "completed_at": if state == "running" || state == "queued" { Value::Null } else { json!(at(r + 9)) },
        "provider": "exponential",
    })
}

/// The lag bench's account plus the big repository's rows.
fn shapes() -> Vec<(&'static str, Vec<Value>)> {
    let mut shapes = seed_shapes_of(ROOTS, RUNS);
    let (mut pulls, mut runs, mut jobs) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..PRS {
        let open = i % 25 == 0;
        // Stacks: every other open PR bases on the open one before it.
        let base = if open && i % 50 == 0 && i >= 25 { format!("exp/big-{}", i - 25) } else { "master".to_string() };
        pulls.push(json!({
            "id": format!("big-pr{i}"), "team_id": "t0", "repository_id": REPO, "number": 10_000 + i,
            "state": if open { if i % 100 == 0 { "draft" } else { "open" } } else { "merged" }, "title": format!("Make the repository page fast, part {i}"),
            "head": format!("exp/big-{i}"), "base": base, "checks_state": if i % 10 == 0 { "failure" } else { "success" },
            "created_at": at(i), "updated_at": at(i),
        }));
    }
    for r in 0..RUNS_BIG {
        let state = match r % 40 { 0 => "running", 1 => "queued", 2 | 3 => "failed", _ => "passed" };
        runs.push(big_run(r, state));
        for j in 0..JOBS {
            jobs.push(json!({
                "id": format!("big-job{r}-{j}"), "team_id": "t0", "run_id": format!("big-run{r}"), "key": format!("job-{j}"), "check": format!("{} / shard {j}", PIPELINES[r % PIPELINES.len()]),
                "position": j, "status": "completed", "conclusion": "success", "queued_at": at(r), "started_at": at(r + 1), "completed_at": at(r + 8),
            }));
        }
    }
    for (shape, rows) in &mut shapes {
        match *shape {
            "pull_requests" => rows.append(&mut pulls),
            "ci_runs" => rows.append(&mut runs),
            "ci_jobs" => rows.append(&mut jobs),
            _ => {}
        }
    }
    shapes
}

fn settle(window: AnyWindowHandle, cx: &mut HeadlessAppContext) {
    for _ in 0..6 {
        frame(window, cx);
        cx.advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }
}

fn open_tab(tab: &str, window: AnyWindowHandle, cx: &mut HeadlessAppContext) -> f64 {
    let started = Instant::now();
    cx.update_window(window, |_, window, cx| {
        crate::settings::repo_page::request_tab(REPO, tab, cx);
        window.refresh();
    })
    .unwrap();
    drain(cx);
    frame(window, cx);
    let ms = started.elapsed().as_secs_f64() * 1e3;
    settle(window, cx);
    ms
}

const WATCH: &[&str] = &["render(RepoPage)", "repo_page.", "frame.prepaint"];

#[test]
#[ignore = "a release bench: run with --ignored --nocapture"]
fn repo_page_bench() {
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let branches: Vec<domain::repo_page::RepoBranch> = std::iter::once("master".to_string())
        .chain((0..BRANCHES - 1).map(|i| format!("exp/big-{}", i * PRS / BRANCHES)))
        .enumerate()
        .map(|(i, name)| domain::repo_page::RepoBranch { name, sha: format!("{:040x}", i * 7_919) })
        .collect();
    crate::settings::repo_page::BENCH_BRANCHES.with(|slot| *slot.borrow_mut() = Some(branches));
    let (mut cx, window, dir) = open_shell(shapes());
    spans.reset();

    let started = Instant::now();
    cx.update_window(window, |_, window, cx| {
        crate::settings::repo_page::request_tab(REPO, "pulls", cx);
        crate::navigation::navigate_from_rail(window, cx, crate::navigation::Screen::Repository { repository_id: REPO.into() });
    })
    .unwrap();
    drain(&mut cx);
    frame(window, &mut cx);
    let first = started.elapsed().as_secs_f64() * 1e3;
    settle(window, &mut cx);
    println!("[repo] open (Pull requests): {first:.1} ms · {}", spans.watched(WATCH));
    assert!(spans.entries("render(RepoPage)") > 0, "the repository page rendered");
    spans.reset();

    for tab in ["pulls", "branches", "runs", "settings", "code"] {
        let opened = open_tab(tab, window, &mut cx);
        println!("[repo] {tab}: switch {opened:.1} ms");
        spans.reset();
        // A frame with nothing changed (the window asked for one).
        let mut again = Vec::new();
        for _ in 0..10 {
            let started = Instant::now();
            cx.update_window(window, |_, window, _| window.refresh()).unwrap();
            drain(&mut cx);
            frame(window, &mut cx);
            again.push(started.elapsed().as_secs_f64() * 1e3);
        }
        println!("[repo] {tab} re-render: {} · {}", stats(&again), spans.watched(WATCH));
        summary(&format!("{tab} re-render"), &again);
        spans.reset();
        // A running pipeline's row changes, and its frame.
        let mut writes = Vec::new();
        for k in 0..10 {
            let started = Instant::now();
            cx.update(|cx| {
                let c = sync::Store::global(cx).collections().clone();
                seed_rows(&c.ci_runs, vec![big_run(k * 40, if k % 2 == 0 { "passed" } else { "running" })], cx);
            });
            drain(&mut cx);
            frame(window, &mut cx);
            writes.push(started.elapsed().as_secs_f64() * 1e3);
        }
        println!("[repo] {tab} CI write: {} · {}", stats(&writes), spans.watched(WATCH));
        println!("[repo] {tab} CI write self time: {}", spans.top(8));
        summary(&format!("{tab} CI write"), &writes);
        spans.reset();
    }
    std::mem::forget(cx);
    std::mem::forget(dir);
}

/// #PERF-27: a switch to a KEPT Repository page against the other top-level
/// tabs, as the tab probe (`EXP_DEV_TAB_PROBE`) times it on a real window:
/// the navigation, what it wakes and its frame. The big repository (on
/// Pull requests) and a small one (the lag account's `repo0-1`), each
/// opened once first, so every timed switch finds its page kept.
/// `EXP_SWITCH_SAMPLES` per target (default 200), `EXP_LAG_STRESS` busy
/// threads.
///
/// ```sh
/// cargo test -p ui --release --lib repo_switch_bench -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a release bench: run with --ignored --nocapture"]
fn repo_switch_bench() {
    use crate::navigation::Screen;
    println!("[switch] stress: {} busy threads", crate::lag_bench::stress());
    let samples: usize = std::env::var("EXP_SWITCH_SAMPLES").ok().and_then(|n| n.parse().ok()).unwrap_or(200);
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let branches: Vec<domain::repo_page::RepoBranch> = std::iter::once("master".to_string())
        .chain((0..BRANCHES - 1).map(|i| format!("exp/big-{}", i * PRS / BRANCHES)))
        .enumerate()
        .map(|(i, name)| domain::repo_page::RepoBranch { name, sha: format!("{:040x}", i * 7_919) })
        .collect();
    crate::settings::repo_page::BENCH_BRANCHES.with(|slot| *slot.borrow_mut() = Some(branches));
    crate::settings::repo_page::BENCH_CODE.with(|on| on.set(true));
    let (mut cx, window, dir) = open_shell(shapes());
    // The big repository on Pull requests, the small one on Code (its
    // default tab: the root's files and README).
    cx.update(|cx| crate::settings::repo_page::request_tab(REPO, "pulls", cx));
    let targets: Vec<(&str, Screen)> = vec![
        ("repository (big, kept)", Screen::Repository { repository_id: REPO.into() }),
        ("home", Screen::Home),
        ("chats", Screen::Chats),
        ("repository (small, Code, kept)", Screen::Repository { repository_id: "repo0-1".into() }),
        ("ci", Screen::Ci),
        ("needs-you", Screen::NeedsYou),
    ];
    let go = |screen: &Screen, cx: &mut HeadlessAppContext| -> f64 {
        let screen = screen.clone();
        let _probe = crate::lag_bench::slow_probe("switch");
        let started = Instant::now();
        cx.update_window(window, |_, window, cx| crate::navigation::navigate_from_rail(window, cx, screen)).unwrap();
        drain(cx);
        frame(window, cx);
        started.elapsed().as_secs_f64() * 1e3
    };
    // Every page opened (and settled) once: the timed switches find them kept.
    for _ in 0..2 {
        for (_, screen) in &targets {
            go(screen, &mut cx);
            settle(window, &mut cx);
        }
    }
    // A: a tour over two kept repositories and the other tabs (each
    // repository switch also changes the shown page). B: one repository
    // and Home (the same kept page each time).
    let one: Vec<(&str, Screen)> = vec![("repository (big, same page)", targets[0].1.clone()), ("home (from the repository)", Screen::Home)];
    for (phase, targets) in [("A", &targets), ("B", &one)] {
        spans.reset();
        let mut ms: Vec<Vec<f64>> = vec![Vec::new(); targets.len()];
        // The page's own render per switch (inclusive: its data, its tree).
        let mut page_ms: Vec<Vec<f64>> = vec![Vec::new(); targets.len()];
        let mut watched: Vec<std::collections::BTreeMap<String, u64>> = vec![Default::default(); targets.len()];
        for _ in 0..samples {
            for (i, (_, screen)) in targets.iter().enumerate() {
                spans.reset();
                ms[i].push(go(screen, &mut cx));
                page_ms[i].push(spans.inclusive_ms("render(RepoPage)"));
                for label in ["render(RepoPage)", "repo_page.data", "repo_page.build", "frame.prepaint", "eui.layout"] {
                    *watched[i].entry(label.to_string()).or_default() += spans.entries(label);
                }
                if ms[i].len() == samples {
                    println!("[switch] {phase} last switch to {}: {:.1} ms · self {}", targets[i].0, ms[i][samples - 1], spans.top(10));
                }
                spans.pause();
                settle(window, &mut cx);
                spans.resume();
            }
        }
        for (i, (name, _)) in targets.iter().enumerate() {
            let per: Vec<String> = watched[i].iter().map(|(label, n)| format!("{label} {:.2}", *n as f64 / samples as f64)).collect();
            println!("[switch] {phase} {name}: {} · per switch: {}", stats(&ms[i]), per.join(", "));
            summary(&format!("switch to {name}"), &ms[i]);
            if page_ms[i].iter().any(|ms| *ms > 0.0) {
                println!("[switch] {phase} {name}: render(RepoPage) per switch: {}", stats(&page_ms[i]));
                summary(&format!("render(RepoPage) on a switch to {name}"), &page_ms[i]);
            }
        }
    }
    std::mem::forget(cx);
    std::mem::forget(dir);
}
