//! #EXP-2441: the three lags of a large account, measured on the WHOLE
//! `Shell` (1600×1000, headless, the real text system): (1) a wheel scroll
//! over the sidebar, (2) the pointer moving over the CI page's rows, (3)
//! keystrokes into the floating Assistant chat's composer. Each sample is
//! the input event's dispatch plus the frame it asks for (input to paint);
//! the spans name where the frame went. The account is seeded in memory at
//! the size of the one that lagged (~820 roots, ~4,800 sessions, ~400 PRs,
//! ~1,600 CI runs with ~41,600 jobs).
//!
//! ```sh
//! cargo test -p ui --release --lib lag_bench -- --ignored --nocapture
//! ```
//!
//! #EXP-2555: `EXP_LAG_STRESS=<n>` spins `n` busy threads in this process
//! for the whole run (`0`/unset = idle; `all` = one per core), the CPU at
//! 100 % the way a build holds it; run it inside a capped scope
//! (`scripts/perf/lag-stress.sh`). Each scenario ends with a
//! `[lag-summary]` line (p50/p95/p99/max) the script collects.

use std::time::{Duration, Instant};

use gpui::{point, px, size, AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, Keystroke, Modifiers, PlatformInput, ScrollDelta, ScrollEvent, Window};
use serde_json::{json, Value};

use crate::shell_bench::headless;
use crate::transcript_bench::percentile;

const ME: &str = "u1";
const TEAMS: usize = 4;
const ROOTS: usize = 820;
const RUNS: usize = 1_600;
const JOBS_PER_RUN: usize = 26;

fn at(n: usize) -> String {
    let secs = n as i64 * 37;
    format!("2026-11-{:02}T{:02}:{:02}:{:02}.000Z", 1 + (secs / 86_400) % 28, (secs / 3600) % 24, (secs / 60) % 60, secs % 60)
}

fn seed_rows<T: sync::ShapeRow + serde::de::DeserializeOwned>(collection: &Entity<sync::Collection<T>>, rows: Vec<Value>, cx: &mut gpui::App) {
    collection.update(cx, |c, cx| {
        for row in rows {
            let row: T = serde_json::from_value(row).expect("a store row");
            c.seed(row.key(), row);
        }
        cx.notify();
    });
}

fn digest(root: &str, n: usize, waiting: bool) -> Value {
    let message = |id: String, kind: &str, body: String| json!({"id": id, "authorKind": kind, "body": body, "createdAt": at(n)});
    let mut digest = json!({
        "first": message(format!("{root}-first"), "user", format!("Please fix the flaky list under crates/ui, round {n}")),
        "preview": message(format!("{root}-preview"), "agent", format!("Pushed the fix for round {n}; CI is running.")),
        "agentAt": at(n),
        "agentTimes": [at(n)],
    });
    if waiting {
        let wait = message(format!("{root}-wait"), "agent", "Which approach should I take?".into());
        digest["waiting"] = wait.clone();
        digest["waits"] = json!([wait]);
    }
    digest
}

/// The account (the viewer `u1`, active team `t0`), as shape rows.
fn seed_shapes() -> Vec<(&'static str, Vec<Value>)> {
    let teams: Vec<Value> = (0..TEAMS).map(|t| json!({"id": format!("t{t}"), "name": format!("Team {t}"), "slug": format!("team-{t}")})).collect();
    let users = vec![json!({"id": ME, "name": "Me", "email": "me@example.test"})];
    let members: Vec<Value> = (0..TEAMS).map(|t| json!({"id": format!("tm{t}"), "team_id": format!("t{t}"), "user_id": ME, "role": "owner"})).collect();
    let (mut boards, mut issues, mut agents, mut sessions, mut links, mut reads, mut messages, mut pulls, mut repos, mut runs, mut jobs) =
        (vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut n = 0usize;
    for t in 0..TEAMS {
        let team = format!("t{t}");
        for b in 0..4 {
            boards.push(json!({"id": format!("b{t}-{b}"), "team_id": team, "name": format!("Board {b}"), "slug": format!("board-{t}-{b}"), "prefix": format!("B{t}{b}"), "color": "#22c55e", "sort_order": b}));
        }
        for i in 0..300 {
            issues.push(json!({"id": format!("i{t}-{i}"), "board_id": format!("b{t}-{}", i % 4), "number": i, "identifier": format!("B{t}{}-{i}", i % 4), "title": format!("Issue {i} of team {t}"), "status": "in_progress"}));
        }
        for r in 0..2 {
            repos.push(json!({"id": format!("repo{t}-{r}"), "team_id": team, "provider": "github", "full_name": format!("acme/repo-{t}-{r}"), "default_branch": "master", "sort_order": r}));
        }
        for a in 0..4 {
            // ONE Assistant (team 0's, the long conversation below): with
            // one per team the widget showed any of them, run by run.
            agents.push(json!({"id": format!("ag{t}-{a}"), "team_id": team, "name": if a == 0 && t == 0 { "Assistant".to_string() } else { format!("Agent {a}") }, "role": if a == 0 && t == 0 { "assistant" } else { "agent" }, "owner_id": ME, "sort_order": a}));
            sessions.push(json!({
                "id": format!("conv{t}-{a}"), "team_id": team, "root_id": format!("conv{t}-{a}"), "agent_id": format!("ag{t}-{a}"),
                "user_id": ME, "status": "idle", "busy": false, "shared": true, "cli": "claude",
                "created_at": at(n), "updated_at": at(n), "digest": digest(&format!("conv{t}-{a}"), n, false),
            }));
        }
        let roots = if t == 0 { ROOTS * 7 / 10 } else { ROOTS / 10 };
        for r in 0..roots {
            n += 1;
            let root = format!("s{t}-{r}");
            let working = r % 12 == 0;
            let waiting = r % 25 == 5;
            let ended = r % 3 == 2;
            sessions.push(json!({
                "id": root, "team_id": team, "root_id": root, "user_id": if r % 4 == 3 { "someone-else" } else { ME },
                "status": if ended { "ended" } else if working { "running" } else { "idle" }, "busy": working, "needs_input": waiting,
                "shared": true, "cli": "claude", "device_id": format!("d{}", r % 3),
                "created_at": at(n), "updated_at": at(n), "title": format!("Fix the flaky list, round {r}"),
                "digest": digest(&root, n, waiting),
            }));
            // ~4.85 sessions per root (Danny: ~4,800 over ~820 roots).
            for k in 0..(r % 9) {
                sessions.push(json!({
                    "id": format!("{root}-c{k}"), "team_id": team, "root_id": root, "parent_id": root, "depth": 1, "user_id": ME,
                    "status": if working && k == 0 { "running" } else { "ended" }, "busy": working && k == 0,
                    "shared": true, "cli": "claude", "created_at": at(n), "updated_at": at(n), "title": format!("Child {k} of {r}"),
                }));
            }
            links.push(json!({"id": format!("l{t}-{r}"), "session_id": root, "issue_id": format!("i{t}-{}", r % 300), "role": "primary", "created_at": at(n)}));
            reads.push(json!({"id": format!("rd{t}-{r}"), "user_id": ME, "session_id": root, "read_at": at(n.saturating_sub(r % 2))}));
            if r % 2 == 0 {
                let merged = r % 6 != 0;
                pulls.push(json!({
                    "id": format!("pr{t}-{r}"), "team_id": team, "root_session_id": root, "repository_id": format!("repo{t}-{}", r % 2),
                    "number": 1000 + n, "state": if merged { "merged" } else { "open" }, "title": format!("Fix the flaky list, round {r}"),
                    "head": format!("exp/session-{r}"), "base": "master", "checks_state": if r % 10 == 0 { "failure" } else { "success" },
                    "created_at": at(n), "updated_at": at(n),
                }));
            }
            for k in 0..3 {
                messages.push(json!({"id": format!("m{t}-{r}-{k}"), "session_id": root, "author_kind": if k % 2 == 0 { "user" } else { "agent" }, "body": format!("Message {k} of {r}: the list under crates/ui still jumps."), "created_at": at(n), "consumed_at": at(n)}));
            }
        }
    }
    // The Assistant conversation the widget shows: a long one.
    for m in 0..600 {
        messages.push(json!({"id": format!("a{m:05}"), "session_id": "conv0-0", "author_kind": if m % 2 == 0 { "user" } else { "agent" }, "body": format!("Assistant message {m}: here is what happened on the board today, with a few more words so it wraps."), "created_at": at(m), "consumed_at": at(m)}));
    }
    // CI: runs over the PRs and the default branches, a dozen jobs each.
    let pr_count = pulls.len();
    for r in 0..RUNS {
        let pr = &pulls[r % pr_count];
        let team = pr["team_id"].as_str().unwrap().to_string();
        let state = match r % 20 { 0 => "running", 1 => "queued", 2 | 3 => "failed", _ => "passed" };
        let branch = r % 5 == 0;
        runs.push(json!({
            "id": format!("run{r}"), "team_id": team, "repository_id": pr["repository_id"], "number": r, "name": "test",
            "sha": format!("{:040x}", r * 7919), "ref": if branch { "refs/heads/master".to_string() } else { format!("refs/heads/{}", pr["head"].as_str().unwrap()) },
            "trigger": if branch { "push" } else { "pull_request" }, "pull_request_id": if branch { Value::Null } else { pr["id"].clone() },
            "state": state, "created_by_user_id": ME, "started_at": at(r), "completed_at": if state == "running" || state == "queued" { Value::Null } else { json!(at(r + 9)) },
            "provider": "exponential",
        }));
        for j in 0..JOBS_PER_RUN {
            let (status, conclusion) = match state {
                "running" if j < 4 => ("in_progress", Value::Null),
                "running" | "queued" => ("queued", Value::Null),
                "failed" if j == 3 => ("completed", json!("failure")),
                _ => ("completed", json!("success")),
            };
            jobs.push(json!({
                "id": format!("job{r}-{j}"), "team_id": team, "run_id": format!("run{r}"), "key": format!("job-{j}"), "check": format!("test / shard {j}"),
                "position": j, "status": status, "conclusion": conclusion, "queued_at": at(r), "started_at": at(r + 1), "completed_at": if status == "completed" { json!(at(r + 8)) } else { Value::Null },
            }));
        }
    }
    vec![
        ("teams", teams),
        ("users", users),
        ("team_members", members),
        ("boards", boards),
        ("issues", issues),
        ("agents", agents),
        ("sessions", sessions),
        ("session_issues", links),
        ("session_reads", reads),
        ("pull_requests", pulls),
        ("messages", messages),
        ("repositories", repos),
        ("ci_runs", runs),
        ("ci_jobs", jobs),
    ]
}

/// The account, seeded into the in-memory collections.
fn seed(cx: &mut gpui::App) -> usize {
    let c = sync::Store::global(cx).collections().clone();
    let mut total = 0;
    for (shape, rows) in seed_shapes() {
        match shape {
            "teams" => seed_rows(&c.teams, rows, cx),
            "users" => seed_rows(&c.users, rows, cx),
            // The bench's store never asked for memberships.
            "team_members" => {}
            "boards" => seed_rows(&c.boards, rows, cx),
            "issues" => seed_rows(&c.issues, rows, cx),
            "agents" => seed_rows(&c.agents, rows, cx),
            "sessions" => {
                total = rows.len();
                seed_rows(&c.sessions, rows, cx)
            }
            "session_issues" => seed_rows(&c.session_issues, rows, cx),
            "session_reads" => seed_rows(&c.session_reads, rows, cx),
            "pull_requests" => seed_rows(&c.pull_requests, rows, cx),
            "messages" => seed_rows(&c.messages, rows, cx),
            "repositories" => seed_rows(&c.repositories, rows, cx),
            "ci_runs" => seed_rows(&c.ci_runs, rows, cx),
            "ci_jobs" => seed_rows(&c.ci_jobs, rows, cx),
            other => unreachable!("an unseeded shape {other}"),
        }
    }
    total
}

/// #EXP-2555: the same account written into an install's store file, for
/// the real-window rig (`scripts/perf/lag-window.sh`): the app opens it
/// offline (its server unreachable) as it opens a synced account.
///
/// ```sh
/// EXP_LAG_SEED_DB=<data>/accounts/<id>/sync-v2.sqlite \
///   cargo test -p ui --release --lib lag_seed_db -- --ignored
/// ```
#[test]
#[ignore = "writes the lag bench's account into EXP_LAG_SEED_DB"]
fn lag_seed_db() {
    let Some(path) = std::env::var_os("EXP_LAG_SEED_DB") else {
        eprintln!("[lag] EXP_LAG_SEED_DB unset: skipped");
        return;
    };
    let path = std::path::PathBuf::from(path);
    std::fs::create_dir_all(path.parent().expect("a directory")).unwrap();
    let store = sync::store::ShapeStore::open(&path).expect("the store file");
    for (shape, rows) in seed_shapes() {
        let spec = sync::shapes::shape_by_name(shape).expect("a shape");
        let msgs: Vec<_> = rows
            .into_iter()
            .map(|row| {
                let Value::Object(value) = row else { unreachable!("a row is an object") };
                let key = sync::store::ShapeStore::page_key(spec, &value).expect("a key");
                sync::protocol::ShapeMessage::Insert { key, value }
            })
            .collect();
        println!("[lag] {shape}: {} rows", msgs.len());
        store.apply_batch(spec, &msgs, None).expect("the batch");
    }
}

fn frame(window: AnyWindowHandle, cx: &mut HeadlessAppContext) {
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).expect("a frame draws");
}

/// One input: its dispatch, what it woke, and the frame it asks for.
fn input(window: AnyWindowHandle, cx: &mut HeadlessAppContext, event: impl FnOnce(&mut Window, &mut gpui::App)) -> f64 {
    let started = Instant::now();
    cx.update_window(window, |_, window, cx| event(window, cx)).unwrap();
    cx.run_until_parked();
    frame(window, cx);
    started.elapsed().as_secs_f64() * 1e3
}

/// What can run now, the clock left where it is (`run_until_parked` jumps
/// it to the next timer).
fn drain(cx: &mut HeadlessAppContext) {
    while cx.background_executor().tick() {}
}

/// A wheel tick as a person turns it: the event, what it wakes now and its
/// frame (input to paint), then `gap` of the clock with whatever falls due
/// in it and its frame (the next tick waits behind that).
fn wheel(window: AnyWindowHandle, cx: &mut HeadlessAppContext, at: gpui::Point<gpui::Pixels>, dy: f32, gap: Duration) -> (f64, f64) {
    let started = Instant::now();
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
        window.dispatch_event(PlatformInput::Scroll(ScrollEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.), px(dy))), ..Default::default() }), cx);
    })
    .unwrap();
    drain(cx);
    frame(window, cx);
    let tick = started.elapsed().as_secs_f64() * 1e3;
    let started = Instant::now();
    cx.advance_clock(gap);
    drain(cx);
    frame(window, cx);
    (tick, started.elapsed().as_secs_f64() * 1e3)
}

fn stats(ms: &[f64]) -> String {
    let mut ms = ms.to_vec();
    ms.sort_by(f64::total_cmp);
    format!("n {} · p50 {:6.2} ms · p95 {:6.2} ms · p99 {:6.2} ms · max {:6.2} ms", ms.len(), percentile(&ms, 0.5), percentile(&ms, 0.95), percentile(&ms, 0.99), percentile(&ms, 1.0))
}

/// #EXP-2555: one machine-readable line per scenario.
fn summary(name: &str, ms: &[f64]) {
    let mut ms = ms.to_vec();
    ms.sort_by(f64::total_cmp);
    println!("[lag-summary] {name}\t{:.2}\t{:.2}\t{:.2}\t{:.2}", percentile(&ms, 0.5), percentile(&ms, 0.95), percentile(&ms, 0.99), percentile(&ms, 1.0));
}

/// #EXP-2555: `EXP_LAG_STRESS` busy threads, spinning until the process ends.
fn stress() -> usize {
    let threads = match std::env::var("EXP_LAG_STRESS").ok().as_deref() {
        None | Some("") => 0,
        Some("all") => std::thread::available_parallelism().map_or(1, |n| n.get()),
        Some(n) => n.parse().expect("EXP_LAG_STRESS = a thread count or `all`"),
    };
    for _ in 0..threads {
        std::thread::spawn(|| {
            let mut x = 0u64;
            loop {
                x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
            }
        });
    }
    threads
}

const WATCH: &[&str] = &["render(", "rail.", "eui.", "ci_", "composer.", "chat_rows.", "needs_you.", "dock.", "steer."];

fn report(name: &str, ms: &[f64], spans: &crate::span_clock::SpanClock) {
    println!("[lag] {name}: {}", stats(ms));
    summary(name, ms);
    println!("[lag] {name} per {} inputs: {}", ms.len(), spans.watched(WATCH));
    println!("[lag] {name} self time: {}", spans.top(12));
    spans.reset();
}

#[test]
#[ignore = "a release bench: run with --ignored --nocapture"]
fn lag_bench() {
    // The widget opens by itself, its composer takes the focus.
    std::env::set_var("EXP_DEV_ASSISTANT_OPEN", "1");
    std::env::set_var("EXP_SKIP_ONBOARDING", "1");
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("accounts.json"),
        json!({"accounts": [{"id": "acc", "instanceUrl": "https://example.test", "userId": ME, "email": "me@example.test", "name": "Me"}]}).to_string(),
    )
    .unwrap();
    let db = dir.path().join("local.sqlite");
    let data = dir.path().to_path_buf();
    println!("[lag] stress: {} busy threads", stress());
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let mut cx = headless();
    let (_changes, rx) = flume::unbounded::<(String, Vec<String>)>();
    let seeding = Instant::now();
    let sessions = cx.update(|cx| {
        crate::init(cx);
        cx.set_global(crate::AuthContext { auth: api::AuthStore::load(data.clone()), client: std::sync::Arc::new(api::AuthClient::new()), data_dir: data });
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        sync::Store::global(cx).clone().connect_local("acc", &db, rx, cx).expect("the store");
        seed(cx)
    });
    cx.run_until_parked();
    println!("[lag] seeded {sessions} sessions in {:.0} ms", seeding.elapsed().as_secs_f64() * 1e3);
    let handle = cx
        .open_window(size(px(1600.), px(1000.)), |window: &mut Window, cx| {
            let shell = cx.new(|cx| crate::Shell::new(0, window, cx));
            cx.new(|cx| gpui_component::Root::new(shell, window, cx))
        })
        .expect("a headless window");
    let window: AnyWindowHandle = handle.into();
    cx.update_window(window, |_, window, _| window.activate_window()).unwrap();
    for _ in 0..30 {
        frame(window, &mut cx);
        cx.advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }
    spans.reset();

    // Idle, focused, working marks in the sidebar: one simulated second in
    // 16.7 ms display ticks, a frame per tick; the main thread's busy time.
    let mut busy = Vec::new();
    for _ in 0..60 {
        let started = Instant::now();
        cx.advance_clock(Duration::from_micros(16_667));
        cx.run_until_parked();
        frame(window, &mut cx);
        busy.push(started.elapsed().as_secs_f64() * 1e3);
    }
    println!("[lag] idle second: busy {:.0} ms", busy.iter().sum::<f64>());
    report("idle tick", &busy, &spans);

    // A whole redraw: every view renders.
    let mut redraws = Vec::new();
    for _ in 0..10 {
        redraws.push(input(window, &mut cx, |window, _| window.refresh()));
    }
    report("whole redraw", &redraws, &spans);

    // (3) Typing into the floating Assistant chat's composer.
    // The widget's composer field (bottom right, beside its "All teams"
    // pill): a click focuses it.
    let field = point(px(1300.), px(866.));
    input(window, &mut cx, |window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: field, pressed_button: None, modifiers: Modifiers::default() }), cx);
        window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: field, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: field, modifiers: Modifiers::default(), click_count: 1 }), cx);
    });
    spans.reset();
    let focused = cx.update_window(window, |_, window, cx| window.focused(cx).is_some()).unwrap();
    println!("[lag] composer focused: {focused}");
    let mut typing = Vec::new();
    for k in 0..40 {
        let key = ["a", "b", "c", "d", "e", "space"][k % 6];
        typing.push(input(window, &mut cx, |window, cx| {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        }));
        cx.advance_clock(Duration::from_millis(40));
        cx.run_until_parked();
    }
    report("typing (keystroke to frame, 40 ms apart)", &typing, &spans);
    // The 150 ms debounce's change reaching the host, and its frame.
    let mut flush = Vec::new();
    for k in 0..12 {
        let key = ["f", "g", "h"][k % 3];
        input(window, &mut cx, |window, cx| {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        });
        cx.advance_clock(Duration::from_millis(200));
        flush.push(input(window, &mut cx, |_, _| {}));
    }
    report("typing pause (debounced change + frame; spans incl. the keystrokes)", &flush, &spans);
    if let Some(dir) = std::env::var_os("EXP_LAG_SHOTS") {
        cx.capture_screenshot(window).expect("the frame").save(std::path::Path::new(&dir).join("lag-typing.png")).expect("the PNG");
        // #EXP-2442: four lines, then twelve, in the widget's composer.
        for (lines, name) in [(4, "lines-4"), (12, "lines-12")] {
            let have = if lines == 4 { 1 } else { 4 };
            for _ in have..lines {
                input(window, &mut cx, |window, cx| {
                    window.dispatch_keystroke(Keystroke::parse("shift-enter").unwrap(), cx);
                    window.dispatch_keystroke(Keystroke::parse("i").unwrap(), cx);
                    window.dispatch_keystroke(Keystroke::parse("h").unwrap(), cx);
                });
            }
            cx.advance_clock(Duration::from_millis(300));
            cx.run_until_parked();
            frame(window, &mut cx);
            cx.capture_screenshot(window).expect("the frame").save(std::path::Path::new(&dir).join(format!("{name}.png"))).expect("the PNG");
        }
    }

    // A working session's row changes (every agent turn lands one): the
    // store write, what it wakes and its frame — the main-thread time a
    // keystroke typed meanwhile waits behind.
    let mut deltas = Vec::new();
    for k in 0..20 {
        let started = Instant::now();
        cx.update(|cx| {
            let c = sync::Store::global(cx).collections().clone();
            let root = format!("s0-{}", (k * 12) % (ROOTS * 7 / 10));
            seed_rows(&c.sessions, vec![json!({
                "id": root, "team_id": "t0", "root_id": root, "user_id": ME, "status": "running", "busy": true,
                "shared": true, "cli": "claude", "device_id": "d0", "created_at": at(1), "updated_at": at(50_000 + k),
                "title": format!("Fix the flaky list, round {}", (k * 12) % (ROOTS * 7 / 10)), "digest": digest(&root, 50_000 + k, false),
            })], cx);
        });
        cx.run_until_parked();
        frame(window, &mut cx);
        deltas.push(started.elapsed().as_secs_f64() * 1e3);
        // The spans name the sample alone, not the frame after the gap.
        spans.pause();
        cx.advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
        frame(window, &mut cx);
        spans.resume();
    }
    println!("[lag] session delta frames drawn per sample: {:.1}", spans.entries("frame.prepaint") as f64 / deltas.len() as f64);
    // #PERF-31: the rail renders (and prepaints its rows) ONCE per update
    // (its rows' surface notified from inside its render re-rendered it on
    // the next frame: 2 per update). The budget: one frame, p95 (machine
    // bound: `EXP_LAG_BUDGET=1` asserts it).
    let rail_renders = spans.entries("render(RailView)");
    let mut sorted = deltas.clone();
    sorted.sort_by(f64::total_cmp);
    let p95 = percentile(&sorted, 0.95);
    report("session delta (write + frame)", &deltas, &spans);
    println!("[lag] session delta budget: p95 {p95:.2} ms of 16.7 ms ({})", if p95 < 16.7 { "within" } else { "OVER" });
    assert!(rail_renders as usize <= deltas.len() + 1, "the rail rendered {rail_renders} times for {} updates", deltas.len());
    assert!(std::env::var_os("EXP_LAG_BUDGET").is_none() || p95 < 16.7, "a session update took {p95:.2} ms p95 (budget: one frame, 16.7 ms)");

    // The pointer moving down the sidebar's rows (no scroll).
    let mut hover = Vec::new();
    for k in 0..60 {
        let at = point(px(130.), px(300. + (k as f32) * 9.));
        hover.push(input(window, &mut cx, |window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
        }));
    }
    report("sidebar hover", &hover, &spans);
    if std::env::var_os("EXP_UI_TRACE").is_some() {
        eprintln!("[lag] ---- scroll starts");
    }

    // (1) Wheel scrolling over the sidebar's rows.
    let rail = point(px(130.), px(520.));
    let (mut scroll, mut between) = (Vec::new(), Vec::new());
    for k in 0..60 {
        let dy = if k < 40 { -40. } else { 40. };
        // A wheel turned steadily: a tick every 25 ms.
        let (tick, gap) = wheel(window, &mut cx, rail, dy, Duration::from_millis(25));
        scroll.push(tick);
        between.push(gap);
    }
    println!("[lag] between wheel ticks: {}", stats(&between));
    summary("between wheel ticks (Home)", &between);
    let settle = input(window, &mut cx, |_, _| {});
    report("sidebar scroll (Home, widget open)", &scroll, &spans);
    println!("[lag] the wheel at rest (the hover's push + frame): {settle:.2} ms");

    // (2) The CI page: the pointer moves down its rows.
    cx.update_window(window, |_, window, cx| crate::navigation::navigate_from_rail(window, cx, crate::navigation::Screen::Ci)).unwrap();
    for _ in 0..10 {
        frame(window, &mut cx);
        cx.advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }
    spans.reset();
    let mut hover = Vec::new();
    for k in 0..80 {
        let at = point(px(900.), px(220. + (k as f32) * 9.));
        hover.push(input(window, &mut cx, |window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
        }));
    }
    report("CI page hover", &hover, &spans);

    let (mut scroll, mut between) = (Vec::new(), Vec::new());
    for k in 0..60 {
        let dy = if k < 40 { -40. } else { 40. };
        // A wheel turned steadily: a tick every 25 ms.
        let (tick, gap) = wheel(window, &mut cx, rail, dy, Duration::from_millis(25));
        scroll.push(tick);
        between.push(gap);
    }
    println!("[lag] between wheel ticks: {}", stats(&between));
    summary("between wheel ticks (CI page)", &between);
    let settle = input(window, &mut cx, |_, _| {});
    report("sidebar scroll (CI page)", &scroll, &spans);
    println!("[lag] the wheel at rest (the hover's push + frame): {settle:.2} ms");

    if let Some(dir) = std::env::var_os("EXP_LAG_SHOTS") {
        let shot = cx.capture_screenshot(window).expect("the frame");
        shot.save(std::path::Path::new(&dir).join("lag-ci.png")).expect("the PNG");
    }
    std::mem::forget(cx);
    std::mem::forget(dir);
}
