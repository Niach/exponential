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

use crate::shell_bench::{gpu_or_skip, headless};
use crate::transcript_bench::percentile;

const ME: &str = "u1";
const TEAMS: usize = 4;
pub(crate) const ROOTS: usize = 820;
pub(crate) const RUNS: usize = 1_600;
pub(crate) const JOBS_PER_RUN: usize = 26;

pub(crate) fn at(n: usize) -> String {
    let secs = n as i64 * 37;
    format!("2026-11-{:02}T{:02}:{:02}:{:02}.000Z", 1 + (secs / 86_400) % 28, (secs / 3600) % 24, (secs / 60) % 60, secs % 60)
}

pub(crate) fn seed_rows<T: sync::ShapeRow + serde::de::DeserializeOwned>(collection: &Entity<sync::Collection<T>>, rows: Vec<Value>, cx: &mut gpui::App) {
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
    seed_shapes_of(ROOTS, RUNS)
}

/// The account with `roots` roots and `runs` CI runs (the gate's frame
/// count runs on a small one: [`one_frame_per_input`]).
pub(crate) fn seed_shapes_of(roots_total: usize, runs_total: usize) -> Vec<(&'static str, Vec<Value>)> {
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
            issues.push(json!({"id": format!("i{t}-{i}"), "board_id": format!("b{t}-{}", i % 4), "number": i, "identifier": format!("B{t}{}-{i}", i % 4), "title": format!("Issue {i} of team {t}"), "status": "in_progress", "priority": "none"}));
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
        let roots = if t == 0 { roots_total * 7 / 10 } else { roots_total / 10 };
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
    for r in 0..runs_total {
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
fn seed(shapes: Vec<(&'static str, Vec<Value>)>, cx: &mut gpui::App) -> usize {
    let c = sync::Store::global(cx).collections().clone();
    let mut total = 0;
    for (shape, rows) in shapes {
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

/// A frame the bench forces (the window may be clean: a test app draws a
/// dirty window by itself at the end of every update, [`frames`]).
pub(crate) fn frame(window: AnyWindowHandle, cx: &mut HeadlessAppContext) {
    FORCED.with(|n| n.set(n.get() + 1));
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).expect("a frame draws");
}

thread_local! {
    static FORCED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// #EXP-2569: the frames the app asked for (a notify dirtied the window),
/// not the ones the bench forced: what a real window draws.
/// Read as a difference over a stretch without a `spans.reset()`.
fn frames(spans: &crate::span_clock::SpanClock) -> i64 {
    spans.entries("frame.prepaint") as i64 - FORCED.with(|n| n.get()) as i64
}

/// #EXP-2728: display ticks a real 20 ms apart until 10 in a row draw
/// nothing. The test's ticks move only the test clock, but some animations
/// (a hover's tint transition, gpui-component's entrances) run on the WALL
/// clock: a fast run reached its next count while one still drew a frame
/// per tick, a slow one did not. Panics if something animates for 5 s.
fn settle_wall_clock(window: AnyWindowHandle, cx: &mut HeadlessAppContext, spans: &crate::span_clock::SpanClock) {
    let began = Instant::now();
    let mut quiet = 0;
    while quiet < 10 {
        assert!(began.elapsed() < Duration::from_secs(5), "still animating after 5 s of wall clock");
        let at = frames(spans);
        std::thread::sleep(Duration::from_millis(20));
        display_tick(window, cx);
        quiet = if frames(spans) == at { quiet + 1 } else { 0 };
    }
}

/// #EXP-2569: one display tick of a real window's frame loop: the clock
/// moves 16.7 ms, what fell due runs, then the next-frame callbacks
/// (animations); a test app draws whatever they dirtied.
fn display_tick(window: AnyWindowHandle, cx: &mut HeadlessAppContext) {
    cx.advance_clock(Duration::from_micros(16_667));
    drain(cx);
    cx.update_window(window, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
}

/// The whole `Shell` (1600×1000, the Assistant widget open) over the
/// account `shapes`, settled; the data dir lives as long as the guard.
pub(crate) fn open_shell(shapes: Vec<(&'static str, Vec<Value>)>) -> (HeadlessAppContext, AnyWindowHandle, tempfile::TempDir) {
    // The widget opens by itself, its composer takes the focus (unless this
    // thread asked for it closed, [`widget_closed`]).
    // #EXP-2637: per test thread, never `set_var` (it leaked into every
    // parallel test of the process: the FAB live tests' widgets opened).
    crate::assistant_fab::dev_open_for_test(true);
    crate::onboarding::skip_for_test(true);
    crate::local_desktops::plain_for_test(true);
    let dir = crate::test_home::tempdir().unwrap();
    std::fs::write(
        dir.path().join("accounts.json"),
        json!({"accounts": [{"id": "acc", "instanceUrl": "http://127.0.0.1:1", "userId": ME, "email": "me@example.test", "name": "Me"}]}).to_string(),
    )
    .unwrap();
    let db = dir.path().join("local.sqlite");
    let data = dir.path().to_path_buf();
    let mut cx = headless();
    let (changes, rx) = flume::unbounded::<(String, Vec<String>)>();
    std::mem::forget(changes);
    let seeding = Instant::now();
    let sessions = cx.update(|cx| {
        crate::init(cx);
        cx.set_global(crate::AuthContext { auth: api::AuthStore::load(data.clone()), client: std::sync::Arc::new(api::AuthClient::new()), data_dir: data });
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        sync::Store::global(cx).clone().connect_local("acc", &db, rx, cx).expect("the store");
        seed(shapes, cx)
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
    (cx, window, dir)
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
pub(crate) fn drain(cx: &mut HeadlessAppContext) {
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

pub(crate) fn stats(ms: &[f64]) -> String {
    let mut ms = ms.to_vec();
    ms.sort_by(f64::total_cmp);
    format!("n {} · p50 {:6.2} ms · p95 {:6.2} ms · p99 {:6.2} ms · max {:6.2} ms", ms.len(), percentile(&ms, 0.5), percentile(&ms, 0.95), percentile(&ms, 0.99), percentile(&ms, 1.0))
}

/// #EXP-2555: one machine-readable line per scenario.
pub(crate) fn summary(name: &str, ms: &[f64]) {
    let mut ms = ms.to_vec();
    ms.sort_by(f64::total_cmp);
    println!("[lag-summary] {name}\t{:.2}\t{:.2}\t{:.2}\t{:.2}", percentile(&ms, 0.5), percentile(&ms, 0.95), percentile(&ms, 0.99), percentile(&ms, 1.0));
}

/// #EXP-2555: `EXP_LAG_STRESS` busy threads, spinning until the process ends.
pub(crate) fn stress() -> usize {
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
    println!("[lag] stress: {} busy threads", stress());
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let (mut cx, window, dir) = open_shell(seed_shapes());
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
    let drawn = frames(&spans);
    for k in 0..40 {
        let key = ["a", "b", "c", "d", "e", "space"][k % 6];
        typing.push(input(window, &mut cx, |window, cx| {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        }));
        cx.advance_clock(Duration::from_millis(40));
        cx.run_until_parked();
    }
    println!("[lag-frames] keystroke\t{:.2}", (frames(&spans) - drawn) as f64 / 40.0);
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
    // #EXP-2632: the frames the app draws, as a real window draws them:
    // the bench forces one only when the write drew none (a forced frame
    // over a window the write already drew is a second whole frame no real
    // window draws).
    let mut deltas = Vec::new();
    // `EXP_LAG_SAMPLES` session updates (default 20): a real p95 wants hundreds.
    let updates: usize = std::env::var("EXP_LAG_SAMPLES").ok().and_then(|n| n.parse().ok()).unwrap_or(20);
    let mut memos = 0;
    for k in 0..updates {
        let probe = slow_probe("session-update");
        let started = Instant::now();
        let drawn = frames(&spans);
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
        if frames(&spans) == drawn {
            frame(window, &mut cx);
        }
        deltas.push(started.elapsed().as_secs_f64() * 1e3);
        drop(probe);
        if k == 0 {
            println!("[lag] first session update after typing: {:.2} ms · {} · self {}", deltas[0], spans.watched(WATCH), spans.top(8));
        }
        if k + 1 == updates {
            memos = spans.entries("cards.memo");
            println!("[lag] session delta Assistant chat view over {updates} updates: {}", spans.watched(&["cards.memo", "steer.conversation_cards", "chat_view"]));
        }
        // The spans name the sample alone, not the frame after the gap.
        spans.pause();
        cx.advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
        frame(window, &mut cx);
        spans.resume();
    }
    println!("[lag] session delta cards.memo spans: {memos} over {updates} updates");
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
    // The gate's bound holds for the default 20 updates; a longer run
    // (`EXP_LAG_SAMPLES`) reports what it saw.
    println!("[lag] rail renders: {rail_renders} for {} updates", deltas.len());
    assert!(updates != 20 || rail_renders as usize <= deltas.len() + 1, "the rail rendered {rail_renders} times for {} updates", deltas.len());
    assert!(std::env::var_os("EXP_LAG_BUDGET").is_none() || p95 < 16.7, "a session update took {p95:.2} ms p95 (budget: one frame, 16.7 ms)");

    // The pointer moving down the sidebar's rows (no scroll).
    let mut hover = Vec::new();
    let drawn = frames(&spans);
    for k in 0..60 {
        let at = point(px(130.), px(300. + (k as f32) * 9.));
        hover.push(input(window, &mut cx, |window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
        }));
    }
    println!("[lag-frames] sidebar hover\t{:.2}", (frames(&spans) - drawn) as f64 / 60.0);
    report("sidebar hover", &hover, &spans);
    if std::env::var_os("EXP_UI_TRACE").is_some() {
        eprintln!("[lag] ---- scroll starts");
    }

    // (1) Wheel scrolling over the sidebar's rows.
    let rail = point(px(130.), px(520.));
    let (mut scroll, mut between) = (Vec::new(), Vec::new());
    let drawn = frames(&spans);
    for k in 0..60 {
        let dy = if k < 40 { -40. } else { 40. };
        // A wheel turned steadily: a tick every 25 ms.
        let (tick, gap) = wheel(window, &mut cx, rail, dy, Duration::from_millis(25));
        scroll.push(tick);
        between.push(gap);
    }
    // #EXP-2569: the frames the app asked for, the bench's own two per tick aside.
    println!("[lag-frames] wheel tick (Home)\t{:.2}", (frames(&spans) - drawn) as f64 / 60.0);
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

/// #EXP-2569 (the PR gate's frame count, machine-independent): ONE frame
/// per input. A wheel tick drew two whole frames (the scroll's, then the
/// hover gpui re-checks after the paint flipping to the row now under the
/// still pointer) plus that flip's hover transition; now the hover waits
/// for the wheel to rest (eUI's `WHEEL_HOVER_REST`). A pointer move and a
/// keystroke draw one frame each (animation frames aside: a hover's
/// transition is a real animation). A small account: the count does not
/// depend on its size.
#[test]
#[ignore = "Flake: EXP-2728"]
fn one_frame_per_input() {
    if !gpu_or_skip("one_frame_per_input") {
        return;
    }
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    // Nothing working or waiting: a run mark's spinner is a real animation
    // (a frame per display tick while one shows), not the input's.
    let mut shapes = seed_shapes_of(120, 20);
    for (shape, rows) in &mut shapes {
        if *shape == "sessions" {
            for row in rows.iter_mut() {
                row["status"] = json!(if row["status"] == "ended" { "ended" } else { "idle" });
                row["busy"] = json!(false);
                row["needs_input"] = json!(false);
                if let Some(digest) = row["digest"].as_object_mut() {
                    digest.remove("waiting");
                    digest.remove("waits");
                }
            }
        }
    }
    let (mut cx, window, _dir) = open_shell(shapes);
    // Settled: the frame loop runs until nothing more is drawn.
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    settle_wall_clock(window, &mut cx, &spans);
    let still = frames(&spans);
    for _ in 0..10 {
        display_tick(window, &mut cx);
    }
    assert_eq!(frames(&spans) - still, 0, "an idle window draws nothing");
    let mv = |at: gpui::Point<gpui::Pixels>| {
        move |window: &mut Window, cx: &mut gpui::App| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
        }
    };
    // `input` then display ticks: (frames the input's dispatch drew,
    // frames over the ticks after it).
    let follow = |cx: &mut HeadlessAppContext, ticks: usize, event: &dyn Fn(&mut Window, &mut gpui::App)| -> (i64, i64) {
        let at = frames(&spans);
        cx.update_window(window, |_, window, cx| event(window, cx)).unwrap();
        drain(cx);
        let dispatched = frames(&spans) - at;
        for _ in 0..ticks {
            display_tick(window, cx);
        }
        (dispatched, frames(&spans) - at - dispatched)
    };

    // The pointer down the sidebar's rows: one frame each (+ the hover's
    // transition, an animation).
    for k in 0..4 {
        settle_wall_clock(window, &mut cx, &spans);
        let (drawn, _) = follow(&mut cx, 20, &mv(point(px(130.), px(300. + k as f32 * 28.))));
        assert_eq!(drawn, 1, "pointer move {k} drew {drawn} frames");
    }

    // A wheel turned steadily over the rows, a tick every 2 display ticks:
    // one frame per tick, nothing else until it rests (before: two, and the
    // hover transitions' frames between them).
    let rail = point(px(130.), px(520.));
    follow(&mut cx, 20, &mv(rail));
    settle_wall_clock(window, &mut cx, &spans);
    let tick = move |window: &mut Window, cx: &mut gpui::App| {
        window.dispatch_event(PlatformInput::Scroll(ScrollEvent { position: rail, delta: ScrollDelta::Pixels(point(px(0.), px(-40.))), ..Default::default() }), cx);
    };
    // The first tick fades the overlay scrollbar in (gpui-component's
    // 300 ms entrance, a real animation on the WALL clock, not the test's):
    // over before the count. #EXP-2798: waited out, not slept: on a loaded
    // machine 400 ms of wall clock left it drawing into the first ticks.
    follow(&mut cx, 24, &tick);
    settle_wall_clock(window, &mut cx, &spans);
    follow(&mut cx, 2, &|_: &mut Window, _: &mut gpui::App| {});
    let per_tick: Vec<(i64, i64)> = (0..8).map(|_| follow(&mut cx, 2, &tick)).collect();
    assert_eq!(per_tick, vec![(1, 0); 8], "(frames per wheel tick, frames between ticks)");
    // At rest, the hover lands: once (+ its transition).
    let (_, rest) = follow(&mut cx, 20, &|_: &mut Window, _: &mut gpui::App| {});
    assert!(rest >= 1, "the hover lands once the wheel rests");

    // Typing into the widget's composer: one frame per keystroke.
    let field = point(px(1300.), px(866.));
    follow(&mut cx, 20, &move |window: &mut Window, cx: &mut gpui::App| {
        window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: field, pressed_button: None, modifiers: Modifiers::default() }), cx);
        window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: field, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: field, modifiers: Modifiers::default(), click_count: 1 }), cx);
    });
    // The first key after the pointer ends gpui's pointer modality (a
    // whole refresh): typed before the count.
    follow(&mut cx, 2, &|window: &mut Window, cx: &mut gpui::App| {
        window.dispatch_keystroke(Keystroke::parse("x").unwrap(), cx);
    });
    for key in ["a", "b", "c", "d"] {
        let (drawn, after) = follow(&mut cx, 2, &move |window: &mut Window, cx: &mut gpui::App| {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        });
        assert_eq!((drawn, after), (1, 0), "keystroke {key}: (frames, frames after)");
    }
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2629: a frame redraws only what changed. Upstream gpui's renderer
/// redrew the WHOLE window for every frame, also for one that only steps an
/// animation (a spinner, a working mark, a hover's tint transition: ~12 ms
/// of GPU per frame on mint's iGPU, the Wayland frame loop waiting on it and
/// every input behind it). The renderer now keeps the last frame and redraws
/// only the region whose primitives changed. On the Home, a hover over a
/// rail row and its transition's animation frames each redraw a sliver of
/// the window, and the kept frame equals a full redraw, pixel for pixel.
/// Fails with `EXP_FULL_REDRAW=1` (upstream's whole-window frames).
#[cfg(target_os = "linux")]
#[test]
#[ignore = "Flake: EXP-2848"]
fn animation_frames_redraw_only_the_animation() {
    if !gpu_or_skip("animation_frames_redraw_only_the_animation") {
        return;
    }
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let (mut cx, window, _dir) = open_shell(seed_shapes_of(120, 20));
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    // A test window renders only when asked for its pixels: once per frame.
    let render = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.render_to_image()).unwrap().expect("a frame's pixels");
    // The first render draws everything: the kept frame starts empty.
    render(&mut cx);
    assert_eq!(gpui_wgpu::last_redrawn_fraction(), Some(1.0), "a new target draws whole");
    let same_as_full_redraw = |cx: &mut HeadlessAppContext, when: &str| {
        let kept = render(cx);
        gpui_wgpu::set_partial_redraw(false);
        let full = render(cx);
        gpui_wgpu::set_partial_redraw(true);
        assert_eq!(kept.dimensions(), full.dimensions());
        let differing = kept.pixels().zip(full.pixels()).filter(|(a, b)| a != b).count();
        assert_eq!(differing, 0, "{when}: {differing} pixels of the kept frame differ from a full redraw");
        // The full redraw left the target matching the scene again.
        render(cx);
    };

    // The pointer onto Board 0, then Board 1 of Team 0 (the GPU rig's hover):
    // each move's frame, then its tint transition's animation frames (on
    // the wall clock: the ticks are a display refresh apart).
    let mut shares = vec![];
    for (k, y) in [332., 360., 332., 360.].into_iter().enumerate() {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: point(px(130.), px(y)), pressed_button: None, modifiers: Modifiers::default() }), cx);
        })
        .unwrap();
        drain(&mut cx);
        for _ in 0..12 {
            let at = frames(&spans);
            std::thread::sleep(Duration::from_millis(17));
            display_tick(window, &mut cx);
            if frames(&spans) > at {
                render(&mut cx);
                shares.push(gpui_wgpu::last_redrawn_fraction().expect("a rendered frame"));
            }
        }
        same_as_full_redraw(&mut cx, &format!("hover {k}"));
    }
    println!("[lag] hover frames: {}, redrawn shares {shares:.4?}", shares.len());
    let changed = shares.iter().filter(|share| **share > 0.0).count();
    assert!(changed >= 4, "the hovers changed pixels in {changed} frames");
    let worst = shares.iter().copied().fold(0.0, f64::max);
    assert!(worst <= 0.03, "a hover frame redrew {:.1} % of the window (a rail row is under 2 %)", worst * 100.0);

    // The rest of a person's walk, each step equal to a full redraw: the
    // wheel over the rail, typing into the Assistant's composer, a board
    // opened (its skeleton rows pulse), the window resized (a new target).
    let mut settle = |cx: &mut HeadlessAppContext, when: &str| -> f64 {
        let mut most = 0.0f64;
        for _ in 0..12 {
            let at = frames(&spans);
            std::thread::sleep(Duration::from_millis(17));
            display_tick(window, cx);
            if frames(&spans) > at {
                render(cx);
                most = most.max(gpui_wgpu::last_redrawn_fraction().expect("a rendered frame"));
            }
        }
        same_as_full_redraw(cx, when);
        most
    };
    let rail = point(px(130.), px(520.));
    for dy in [-40., -40., 80.] {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::Scroll(ScrollEvent { position: rail, delta: ScrollDelta::Pixels(point(px(0.), px(dy))), ..Default::default() }), cx);
        })
        .unwrap();
        drain(&mut cx);
        // The sidebar's column, not the window (a list row more used to
        // shift every later draw order and redraw everything).
        let most = settle(&mut cx, &format!("wheel {dy}"));
        assert!(most <= 0.25, "a wheel tick over the sidebar redrew {:.1} % of the window", most * 100.0);
    }
    let field = point(px(1300.), px(866.));
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: field, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: field, modifiers: Modifiers::default(), click_count: 1 }), cx);
    })
    .unwrap();
    for key in ["h", "e", "l", "l", "o", "space", "w", "backspace"] {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        })
        .unwrap();
        drain(&mut cx);
        settle(&mut cx, &format!("key {key}"));
    }
    cx.update_window(window, |_, window, cx| crate::navigation::navigate_from_rail(window, cx, crate::navigation::Screen::BoardIssues { board_id: "b0-0".into() })).unwrap();
    drain(&mut cx);
    settle(&mut cx, "a board opened");
    settle(&mut cx, "the board's frames after");
    cx.update_window(window, |_, window, _| window.resize(size(px(1200.), px(800.)))).unwrap();
    frame(window, &mut cx);
    render(&mut cx);
    assert_eq!(gpui_wgpu::last_redrawn_fraction(), Some(1.0), "a resized window draws whole");
    settle(&mut cx, "after a resize");
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// A seed with nothing working or waiting: no run mark's spinner animates.
#[cfg(target_os = "linux")]
fn still_shapes(sessions: usize, issues: usize) -> Vec<(&'static str, Vec<serde_json::Value>)> {
    let mut shapes = seed_shapes_of(sessions, issues);
    for (shape, rows) in &mut shapes {
        if *shape == "sessions" {
            for row in rows.iter_mut() {
                row["status"] = json!(if row["status"] == "ended" { "ended" } else { "idle" });
                row["busy"] = json!(false);
                row["needs_input"] = json!(false);
                if let Some(digest) = row["digest"].as_object_mut() {
                    digest.remove("waiting");
                    digest.remove("waits");
                }
            }
        }
    }
    shapes
}

/// #EXP-2555: a path batch (eUI's icons are paths) rasterizes into a
/// canvas the size of what it shows. Upstream cleared and resolved a
/// frame-sized 4x MSAA texture per batch, on every frame however small (two
/// batches: ~1.4 ms of GPU per frame on mint's iGPU). The pixels are the
/// ones the frame-sized canvas drew (within one level of 255), for whole
/// frames and for a hover's partial ones, on whatever adapter the test
/// machine has (`ZED_DEVICE_ID` picks another).
#[cfg(target_os = "linux")]
#[test]
fn path_canvases_draw_what_a_frame_sized_canvas_drew() {
    if !gpu_or_skip("path_canvases_draw_what_a_frame_sized_canvas_drew") {
        return;
    }
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    // Nothing working or waiting: a run mark's spinner turns between the
    // kept frame and the upstream one (a board's rows show them).
    let (mut cx, window, _dir) = open_shell(still_shapes(120, 20));
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    let render = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.render_to_image()).unwrap().expect("a frame's pixels");
    render(&mut cx);
    // The pixels two images differ in by more than `level` in a channel, and
    // the box around them.
    let differ = |a: &image::RgbaImage, b: &image::RgbaImage, level: u8| {
        assert_eq!(a.dimensions(), b.dimensions());
        let at: Vec<(u32, u32)> = a.enumerate_pixels().zip(b.pixels()).filter(|((_, _, p), q)| p.0.iter().zip(q.0.iter()).any(|(p, q)| p.abs_diff(*q) > level)).map(|((x, y, _), _)| (x, y)).collect();
        let span = at.iter().fold(None, |acc: Option<(u32, u32, u32, u32)>, &(x, y)| Some(acc.map_or((x, y, x, y), |(a, b, c, d)| (a.min(x), b.min(y), c.max(x), d.max(y)))));
        (at.len(), span)
    };
    let dump = |when: &str, images: &[(&str, &image::RgbaImage)]| {
        if let Some(dir) = std::env::var_os("EXP_DIFF_DIR") {
            for (name, image) in images {
                image.save(std::path::Path::new(&dir).join(format!("{}-{name}.png", when.replace(' ', "-")))).expect("a diff image");
            }
        }
    };
    let same_as_frame_sized = |cx: &mut HeadlessAppContext, kept: image::RgbaImage, when: &str| {
        gpui_wgpu::set_partial_redraw(false);
        let ours = render(cx);
        gpui_wgpu::set_path_canvas_whole(true);
        let upstream = render(cx);
        gpui_wgpu::set_path_canvas_whole(false);
        gpui_wgpu::set_partial_redraw(true);
        // One frame-sized canvas per path batch (a hover's frame can hold two).
        let whole = gpui_wgpu::last_path_canvas_fraction().expect("the frame draws icons");
        assert!(whole >= 1.0 && whole.fract() == 0.0, "{when}: the frame-sized canvases drew {whole} windows");
        // A canvas moves a path's vertices by its origin: NVIDIA's
        // rasterizer (mint's IDE adapter) shades a few antialiased edge
        // pixels of a large curve (the Assistant's disc) one level apart.
        let (paths, paths_at) = differ(&ours, &upstream, 1);
        let (redraw, redraw_at) = differ(&kept, &ours, 0);
        if paths + redraw > 0 {
            dump(when, &[("kept", &kept), ("ours", &ours), ("upstream", &upstream)]);
        }
        // The canvases: a whole frame drawn with them is upstream's.
        assert_eq!(paths, 0, "{when}: {paths} pixels differ by more than a level from frame-sized path canvases, within {paths_at:?}");
        // The kept frame (partial redraws on small canvases) is the whole one.
        assert_eq!(redraw, 0, "{when}: the kept frame differs from a whole redraw in {redraw} pixels, within {redraw_at:?}");
        render(cx);
    };
    // A whole frame: the batches' canvases hold their icons, not the window.
    gpui_wgpu::set_partial_redraw(false);
    let whole = render(&mut cx);
    gpui_wgpu::set_partial_redraw(true);
    let share = gpui_wgpu::last_path_canvas_fraction().expect("the Home draws icons");
    println!("[lag] a whole frame's path canvases: {:.1} % of the window", share * 100.0);
    same_as_frame_sized(&mut cx, whole, "a whole frame");
    // A hover's frames: only the icons in the redrawn row rasterize.
    let mut most = 0.0f64;
    for (k, y) in [332., 360., 332.].into_iter().enumerate() {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: point(px(130.), px(y)), pressed_button: None, modifiers: Modifiers::default() }), cx);
        })
        .unwrap();
        drain(&mut cx);
        let mut last = None;
        for _ in 0..12 {
            let at = frames(&spans);
            std::thread::sleep(Duration::from_millis(17));
            display_tick(window, &mut cx);
            if frames(&spans) > at {
                last = Some(render(&mut cx));
                most = most.max(gpui_wgpu::last_path_canvas_fraction().unwrap_or(0.0));
            }
        }
        let kept = match last {
            Some(kept) => kept,
            None => render(&mut cx),
        };
        same_as_frame_sized(&mut cx, kept, &format!("hover {k}"));
    }
    println!("[lag] a hover frame's path canvases: at most {:.2} % of the window", most * 100.0);
    assert!(most <= 0.03, "a hover frame rasterized paths into {:.1} % of the window", most * 100.0);
    // A board opened: its rows' icons.
    cx.update_window(window, |_, window, cx| crate::navigation::navigate_from_rail(window, cx, crate::navigation::Screen::BoardIssues { board_id: "b0-0".into() })).unwrap();
    drain(&mut cx);
    // Settled: the navigation's transition is over before the two renders.
    settle_wall_clock(window, &mut cx, &spans);
    let board = render(&mut cx);
    same_as_frame_sized(&mut cx, board, "a board opened");
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2555 (the PR gate, machine-independent): ONE frame per session
/// write, and the Assistant widget's chat view (its `root_chat_view`, the
/// steer view's cards and suggestions) is not derived again by a write
/// outside its conversation. A session row lands on every agent turn: it
/// drew 2-3 frames (the chat's queued refresh notified whatever it read),
/// the widget re-deriving its whole chat (#PERF-32) per write. Idle rows
/// (a run mark's spinner is a real animation, a frame per display tick).
#[test]
fn one_frame_per_session_write() {
    if !gpu_or_skip("one_frame_per_session_write") {
        return;
    }
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let mut shapes = seed_shapes_of(120, 20);
    for (shape, rows) in &mut shapes {
        if *shape == "sessions" {
            for row in rows.iter_mut() {
                row["status"] = json!(if row["status"] == "ended" { "ended" } else { "idle" });
                row["busy"] = json!(false);
                row["needs_input"] = json!(false);
                if let Some(digest) = row["digest"].as_object_mut() {
                    digest.remove("waiting");
                    digest.remove("waits");
                }
            }
        }
    }
    let (mut cx, window, _dir) = open_shell(shapes);
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    settle_wall_clock(window, &mut cx, &spans);
    // Roots of the widget's team (t0), outside its conversation: an agent
    // turn moves the title, the digest and `updated_at`; the rest stays
    // as seeded (the owner, the device: no move between rail groups).
    let write = |cx: &mut HeadlessAppContext, r: usize, k: usize| {
        let root = format!("s0-{r}");
        cx.update(|cx| {
            let c = sync::Store::global(cx).collections().clone();
            seed_rows(&c.sessions, vec![json!({
                "id": root, "team_id": "t0", "root_id": root, "user_id": if r % 4 == 3 { "someone-else" } else { ME }, "status": "idle", "busy": false,
                "needs_input": false, "shared": true, "cli": "claude", "device_id": format!("d{}", r % 3), "created_at": at(1), "updated_at": at(60_000 + k),
                "title": format!("Renamed by turn {k}"), "digest": digest(&root, 60_000 + k, false),
            })], cx);
        });
    };
    // The viewer's idle roots (not ended, not working; another member's
    // row lights unread, an animation).
    let roots: Vec<usize> = (1..).filter(|r| r % 3 != 2 && r % 12 != 0 && r % 4 != 3).take(7).collect();
    // The first write of the run warms what a first write builds.
    write(&mut cx, roots[0], 0);
    for _ in 0..20 {
        display_tick(window, &mut cx);
    }
    // #EXP-2801: a write's row transition can run on the WALL clock; its
    // last frames landed in the NEXT write's dispatch on a slow run
    // ([(1,1,0), (1,1,0), (2,2,0), …], frames after: [0, 8, …]). Every
    // write is measured from a window that is really still.
    settle_wall_clock(window, &mut cx, &spans);
    // Per write: (frames its dispatch drew, the rail's renders in them,
    // new chat views), then the frames over the display ticks after it
    // (a row's own transition is a real animation, not the write's).
    let mut per_write = Vec::new();
    let mut after = Vec::new();
    for (k, &r) in roots[1..].iter().enumerate() {
        spans.reset();
        let at_frames = frames(&spans);
        let views = crate::session_data::ROOT_CHAT_VIEWS_NEW.with(std::cell::Cell::get);
        // #EXP-2801: the Getting-started block refetches on a render more
        // than 3 s of wall clock after its last round (here every round
        // fails: the block stays loading); a slow run reached that in some
        // write's render, a fast one did not. Every write reaches it now.
        cx.update(crate::getting_started::GettingStartedProgress::expire_fetch_throttle);
        write(&mut cx, r, k + 1);
        drain(&mut cx);
        per_write.push((
            frames(&spans) - at_frames,
            spans.entries("render(RailView)"),
            crate::session_data::ROOT_CHAT_VIEWS_NEW.with(std::cell::Cell::get) - views,
        ));
        let dispatched = frames(&spans);
        for _ in 0..20 {
            display_tick(window, &mut cx);
        }
        settle_wall_clock(window, &mut cx, &spans);
        after.push(frames(&spans) - dispatched);
        if std::env::var_os("EXP_LAG_DEBUG").is_some() {
            println!("[lag] write {k}: {}", spans.watched(WATCH));
        }
    }
    println!("[lag] (frames, rail renders, new chat views) per session write: {per_write:?}, frames after: {after:?}");
    assert_eq!(per_write, vec![(1, 1, 0); 6], "(frames, rail renders, new Assistant chat views) per unrelated session write");
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2555: a streamed message (an agent turn's transcript row, outside
/// any open chat) does not re-render the cached tab band: the band, the dock
/// (`ScreensPanel`) and Chats read the session rows, not the transcripts.
/// The dock still renders once per message here, as a descendant's notify
/// (the open Assistant widget's chat reaches the Home page behind it,
/// #EXP-2638), so only the band is gated.
#[test]
fn a_streamed_message_renders_no_tab_band() {
    if !gpu_or_skip("a_streamed_message_renders_no_tab_band") {
        return;
    }
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let (mut cx, window, _dir) = open_shell(seed_shapes_of(120, 20));
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    let write = |cx: &mut HeadlessAppContext, k: usize| {
        cx.update(|cx| {
            let c = sync::Store::global(cx).collections().clone();
            seed_rows(&c.messages, vec![json!({"id": format!("stream{k:06}"), "session_id": "s1-10", "author_kind": "agent", "body": format!("Streaming {k}"), "created_at": at(90_000 + k)})], cx);
        });
    };
    write(&mut cx, 0);
    for _ in 0..20 {
        display_tick(window, &mut cx);
    }
    let mut renders = Vec::new();
    let mut ms = Vec::new();
    for k in 1..=20 {
        spans.reset();
        let started = Instant::now();
        write(&mut cx, k);
        drain(&mut cx);
        display_tick(window, &mut cx);
        ms.push(started.elapsed().as_secs_f64() * 1e3);
        renders.push((spans.entries("render(ScreensPanel)"), spans.entries("render(TabBarRegion)")));
        if std::env::var_os("EXP_LAG_DEBUG").is_some() {
            println!("[lag] message {k}: {}", spans.watched(&["render("]));
        }
    }
    summary("streamed message", &ms);
    println!("[lag] (ScreensPanel, TabBarRegion) renders per streamed message: {renders:?}");
    assert!(renders.iter().all(|(_, band)| *band == 0), "the tab band rendered on a streamed message: {renders:?}");
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2636 (the PR gate, machine-independent): a keystroke in the HOME
/// composer (the widget closed, what `lag-gpu.sh`'s `probe-key` types)
/// draws ONE frame and nothing over the 250 ms after it (the draft's
/// 150 ms debounced save draws none; the caret's blink-off at 300 ms is a
/// real animation), and renders only the Home path: the cached rail and tab
/// band are reused.
#[test]
fn home_typing_draws_one_frame() {
    if !gpu_or_skip("home_typing_draws_one_frame") {
        return;
    }
    WIDGET_CLOSED.with(|c| c.set(true));
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let mut shapes = seed_shapes_of(120, 20);
    for (shape, rows) in &mut shapes {
        if *shape == "sessions" {
            for row in rows.iter_mut() {
                row["status"] = json!(if row["status"] == "ended" { "ended" } else { "idle" });
                row["busy"] = json!(false);
                row["needs_input"] = json!(false);
                if let Some(digest) = row["digest"].as_object_mut() {
                    digest.remove("waiting");
                    digest.remove("waits");
                }
            }
        }
    }
    let (mut cx, window, _dir) = open_shell(shapes);
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    home_field(window, &mut cx, &spans);
    let typed = |cx: &mut HeadlessAppContext, key: &'static str| -> (i64, i64) {
        let at = frames(&spans);
        cx.update_window(window, |_, window, cx| {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        })
        .unwrap();
        drain(cx);
        let drawn = frames(&spans) - at;
        for _ in 0..15 {
            display_tick(window, cx);
        }
        (drawn, frames(&spans) - at - drawn)
    };
    // The first key after the pointer ends gpui's pointer modality (a
    // whole refresh): typed before the count.
    typed(&mut cx, "x");
    spans.reset();
    let per_key: Vec<(i64, i64)> = ["a", "backspace", "b", "c", "backspace", "d"].into_iter().map(|key| typed(&mut cx, key)).collect();
    assert_eq!(per_key, vec![(1, 0); 6], "(frames at the key, frames in the 250 ms after) per Home keystroke");
    assert_eq!(spans.entries("render(ChatScreenView)"), 6, "the Home screen renders once per key");
    for reused in ["render(RailView)", "render(TabBarRegion)", "render(SidebarRegion)"] {
        assert_eq!(spans.entries(reused), 0, "{reused}: a cached region re-rendered by a Home keystroke");
    }
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2798: presses the Home composer's text field and returns where.
/// The composer sits in a centred column whose height follows the rows
/// under it (the agent's account row, its readiness), so a fixed point hit
/// its bottom tool row once #217 grew them and the keys typed into
/// nothing. Up the column's middle from the composer's bottom edge (above
/// it are the agent tabs), the field is the first press after which a
/// second typed key still renders the Home screen (the first after any
/// press ends gpui's pointer modality: a whole refresh, focused or not).
fn home_field(window: AnyWindowHandle, cx: &mut HeadlessAppContext, spans: &crate::span_clock::SpanClock) -> gpui::Point<gpui::Pixels> {
    let key = |cx: &mut HeadlessAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_keystroke(Keystroke::parse("x").unwrap(), cx);
        })
        .unwrap();
        drain(cx);
        for _ in 0..15 {
            display_tick(window, cx);
        }
    };
    for y in (480..=600).rev().step_by(8) {
        let at = point(px(935.), px(y as f32));
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
            window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
            window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
        })
        .unwrap();
        for _ in 0..30 {
            display_tick(window, cx);
        }
        key(cx);
        let rendered = spans.entries("render(ChatScreenView)");
        key(cx);
        if spans.entries("render(ChatScreenView)") > rendered {
            return at;
        }
    }
    panic!("no press up the Home composer's middle (x 935, y 600 to 480) focuses its text field")
}

thread_local! {
    static WIDGET_CLOSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The Assistant widget stays closed on this thread's shell (the Home
/// composer typed into, as on the Wayland rig, `lag-gpu.sh`).
pub(crate) fn widget_closed() -> bool {
    WIDGET_CLOSED.with(std::cell::Cell::get)
}

/// #EXP-2555 typing probe: keystrokes into the HOME composer (the widget
/// closed, `lag-gpu.sh`'s `probe-key`), per key: the frames its dispatch
/// drew, the frames over the 500 ms after it (the draft's debounced save,
/// the caret), the views it rendered and where the time went.
#[test]
#[ignore = "a release probe: run with --ignored --nocapture"]
fn home_typing_probe() {
    WIDGET_CLOSED.with(|c| c.set(true));
    println!("[lag] stress: {} busy threads", stress());
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let (mut cx, window, _dir) = open_shell(seed_shapes());
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    let follow = |cx: &mut HeadlessAppContext, ticks: usize, event: &dyn Fn(&mut Window, &mut gpui::App)| -> (i64, i64, f64) {
        let at = frames(&spans);
        let started = Instant::now();
        cx.update_window(window, |_, window, cx| event(window, cx)).unwrap();
        drain(cx);
        let ms = started.elapsed().as_secs_f64() * 1e3;
        let dispatched = frames(&spans) - at;
        for _ in 0..ticks {
            display_tick(window, cx);
        }
        (dispatched, frames(&spans) - at - dispatched, ms)
    };
    let field = home_field(window, &mut cx, &spans);
    follow(&mut cx, 20, &move |window: &mut Window, cx: &mut gpui::App| {
        window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: field, pressed_button: None, modifiers: Modifiers::default() }), cx);
        window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: field, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: field, modifiers: Modifiers::default(), click_count: 1 }), cx);
    });
    follow(&mut cx, 30, &|window: &mut Window, cx: &mut gpui::App| {
        window.dispatch_keystroke(Keystroke::parse("x").unwrap(), cx);
    });
    // Which display tick after a key draws its later frame.
    let mut at_tick = std::collections::BTreeMap::<usize, usize>::new();
    for k in 0..10 {
        let key = ["a", "backspace"][k % 2];
        let before = frames(&spans);
        cx.update_window(window, |_, window, cx| { window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx); }).unwrap();
        drain(&mut cx);
        let mut last = frames(&spans);
        assert_eq!(last - before, 1);
        for t in 1..=40 {
            display_tick(window, &mut cx);
            let now = frames(&spans);
            if now > last {
                *at_tick.entry(t).or_default() += (now - last) as usize;
                if k == 0 {
                    println!("[lag] tick {t} frame: {}", spans.watched(&["render("]));
                }
            }
            last = now;
        }
        if k == 0 { spans.reset(); }
    }
    println!("[lag] home typing: later frames by display tick after the key: {at_tick:?}");
    let mut ms = Vec::new();
    let mut counts = Vec::new();
    spans.reset();
    for k in 0..30 {
        let key = ["a", "backspace"][k % 2];
        let (drawn, after, t) = follow(&mut cx, 30, &move |window: &mut Window, cx: &mut gpui::App| {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        });
        ms.push(t);
        counts.push((drawn, after));
    }
    println!("[lag] home typing (frames at the key, frames in the 500 ms after): {counts:?}");
    println!("[lag] home typing renders per 30 keys (+ their later frames): {}", spans.watched(&["render(", "composer.", "eui.", "frame."]));
    println!("[lag] home typing self time: {}", spans.top(30));
    summary("home typing (dispatch + its frame)", &ms);
    if let Some(dir) = std::env::var_os("EXP_LAG_SHOTS") {
        cx.capture_screenshot(window).expect("the frame").save(std::path::Path::new(&dir).join("home-typing.png")).expect("the PNG");
    }
    // Keys only, no ticks between them: the dispatch + its frame alone.
    spans.reset();
    let mut ms = Vec::new();
    for k in 0..30 {
        let key = ["a", "backspace"][k % 2];
        ms.push(input(window, &mut cx, move |window, cx| { window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx); }));
        display_tick(window, &mut cx);
    }
    println!("[lag] home key-only renders: {}", spans.watched(&["render(", "composer.", "eui.", "frame."]));
    println!("[lag] home key-only self time: {}", spans.top(30));
    summary("home typing (input + forced frame)", &ms);
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2636 probe: the widget OPEN; keys typed into its composer, then
/// into the Home composer behind it: which views each key renders.
#[test]
#[ignore = "a release probe: run with --ignored --nocapture"]
fn widget_typing_probe() {
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let (mut cx, window, _dir) = open_shell(seed_shapes());
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    let click = |cx: &mut HeadlessAppContext, at: gpui::Point<gpui::Pixels>| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
            window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
            window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
        })
        .unwrap();
        for _ in 0..20 {
            display_tick(window, cx);
        }
    };
    let key = |cx: &mut HeadlessAppContext, key: &'static str| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        })
        .unwrap();
        drain(cx);
        for _ in 0..2 {
            display_tick(window, cx);
        }
    };
    for (name, at) in [("widget", point(px(1300.), px(866.))), ("home", point(px(935.), px(571.)))] {
        click(&mut cx, at);
        key(&mut cx, "x");
        spans.reset();
        let at_frames = frames(&spans);
        for k in 0..10 {
            key(&mut cx, ["a", "backspace"][k % 2]);
        }
        println!("[lag] {name} typing: {} frames per 10 keys; renders: {}", frames(&spans) - at_frames, spans.watched(&["render("]));
    }
    std::mem::forget(cx);
    std::mem::forget(_dir);
}


/// #EXP-2555 (the PR gate, machine-independent): a hover frame re-renders
/// only what the hover changed. The Home screen and the dock around it are
/// cached views; a hover in the rail or over the screen must not rebuild
/// them (render, layout, prepaint and paint: ~2-6 ms of a hover frame, twice
/// that under load). It did on every frame: the composer's readiness row
/// notified itself from the screen's render, so the screen, and with it the
/// cached dock, was dirty for every next frame. And the cached paint
/// replayed equals a fresh render, pixel for pixel.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "Flake: EXP-2800"]
fn hover_frames_reuse_the_screen() {
    if !gpu_or_skip("hover_frames_reuse_the_screen") {
        return;
    }
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let (mut cx, window, _dir) = open_shell(seed_shapes_of(120, 20));
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    let image = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.render_to_image()).unwrap().expect("a frame's pixels");
    for (k, (x, y)) in [(130., 332.), (130., 360.), (900., 300.), (130., 332.)].into_iter().enumerate() {
        for _ in 0..30 {
            display_tick(window, &mut cx);
        }
        spans.reset();
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: point(px(x), px(y)), pressed_button: None, modifiers: Modifiers::default() }), cx);
        })
        .unwrap();
        drain(&mut cx);
        let rebuilt: Vec<&str> = ["ScreensPanel", "ChatScreenView", "MentionInput", "ReadinessBlock"]
            .into_iter()
            .filter(|view| spans.entries(&format!("render({view})")) > 0)
            .collect();
        println!("[lag] hover {k}: {}", spans.watched(&["render("]));
        assert!(spans.entries("frame.prepaint") >= 1, "hover {k} drew a frame");
        assert!(rebuilt.is_empty(), "hover {k} rebuilt the cached screen: {rebuilt:?}");
        // The replayed paint equals a fresh render of every view.
        let kept = image(&mut cx);
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        let fresh = image(&mut cx);
        let differing = kept.pixels().zip(fresh.pixels()).filter(|(a, b)| a != b).count();
        assert_eq!(differing, 0, "hover {k}: the cached frame differs from a fresh render in {differing} pixels");
    }
    // The rest of a walk, the cached frame against a fresh render after
    // each step: the wheel over the rail, typing into the Home composer,
    // boards opened from the rail (a click), the CI page and back Home.
    let mut same_as_fresh = |cx: &mut HeadlessAppContext, when: &str| {
        for _ in 0..30 {
            display_tick(window, cx);
        }
        let kept = image(cx);
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        let fresh = image(cx);
        let (differing, at) = changed(&kept, &fresh, 2.);
        if differing > 0 {
            if let Some(dir) = std::env::var_os("EXP_LAG_SHOTS") {
                kept.save(std::path::Path::new(&dir).join("cached.png")).expect("the PNG");
                fresh.save(std::path::Path::new(&dir).join("fresh.png")).expect("the PNG");
            }
        }
        assert_eq!(differing, 0, "{when}: the cached frame differs from a fresh render in {differing} pixels, within {at:?}");
    };
    let rail = point(px(130.), px(520.));
    for dy in [-120., 120.] {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::Scroll(ScrollEvent { position: rail, delta: ScrollDelta::Pixels(point(px(0.), px(dy))), ..Default::default() }), cx);
        })
        .unwrap();
        drain(&mut cx);
        same_as_fresh(&mut cx, &format!("wheel {dy}"));
    }
    let click = |cx: &mut HeadlessAppContext, at: gpui::Point<gpui::Pixels>| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
            window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
            window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
        })
        .unwrap();
        drain(cx);
    };
    click(&mut cx, point(px(935.), px(571.)));
    for key in ["h", "i", "space", "backspace"] {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        })
        .unwrap();
        drain(&mut cx);
        same_as_fresh(&mut cx, &format!("key {key}"));
    }
    click(&mut cx, point(px(130.), px(332.)));
    same_as_fresh(&mut cx, "a board opened");
    click(&mut cx, point(px(130.), px(360.)));
    same_as_fresh(&mut cx, "another board");
    for screen in [crate::navigation::Screen::Ci, crate::navigation::Screen::Home] {
        cx.update_window(window, |_, window, cx| crate::navigation::navigate_from_rail(window, cx, screen.clone())).unwrap();
        drain(&mut cx);
        same_as_fresh(&mut cx, &format!("{screen:?}"));
    }
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2555 click probe: `lag-gpu.sh`'s `probe-click` (Board 0 ↔ Board 1
/// of Team 0 from the rail, the widget closed): per click the dispatch and
/// the frame it draws, and where that frame's main-thread time goes.
#[test]
#[ignore = "a release probe: run with --ignored --nocapture"]
fn click_probe() {
    WIDGET_CLOSED.with(|c| c.set(true));
    println!("[lag] stress: {} busy threads", stress());
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let (mut cx, window, _dir) = open_shell(seed_shapes());
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    let click = |cx: &mut HeadlessAppContext, at: gpui::Point<gpui::Pixels>| -> (f64, i64) {
        let drawn = frames(&spans);
        let started = Instant::now();
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
            window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
            window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
        })
        .unwrap();
        drain(cx);
        if frames(&spans) == drawn {
            frame(window, cx);
        }
        (started.elapsed().as_secs_f64() * 1e3, frames(&spans) - drawn)
    };
    let rows = [point(px(130.), px(332.)), point(px(130.), px(360.))];
    for k in 0..6 {
        click(&mut cx, rows[k % 2]);
        for _ in 0..20 {
            display_tick(window, &mut cx);
        }
    }
    // The ticks after each click (its follow-up frames), counted apart.
    spans.reset();
    let mut later = Vec::new();
    for k in 0..10 {
        click(&mut cx, rows[k % 2]);
        let f = frames(&spans);
        for _ in 0..20 {
            display_tick(window, &mut cx);
        }
        later.push(frames(&spans) - f);
    }
    println!("[lag] click later frames per click (20 ticks): {later:?}");
    println!("[lag] 10 clicks + ticks renders: {}", spans.watched(&["render("]));
    spans.reset();
    let mut ms = Vec::new();
    let mut drawn = Vec::new();
    for k in 0..40 {
        let (t, n) = click(&mut cx, rows[k % 2]);
        ms.push(t);
        drawn.push(n);
        spans.pause();
        for _ in 0..20 {
            display_tick(window, &mut cx);
        }
        spans.resume();
    }
    println!("[lag] frames drawn at the click: {drawn:?}");
    println!("[lag] click renders (40 clicks + ticks): {}", spans.watched(&["render(", "eui.", "frame.", "board", "rail."]));
    println!("[lag] click self time: {}", spans.top(40));
    summary("click (dispatch + its frame)", &ms);
    if let Some(dir) = std::env::var_os("EXP_LAG_SHOTS") {
        cx.capture_screenshot(window).expect("the frame").save(std::path::Path::new(&dir).join("click.png")).expect("the PNG");
    }
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2555 refresh probe: a whole-window refresh frame over a settled
/// board (Board 0 of Team 0, the widget closed), what every frame that
/// redraws the board's rows pays; the min and p10 are the steadiest
/// numbers on a busy machine (`[lag-min]`).
#[test]
#[ignore = "a release probe: run with --ignored --nocapture"]
fn redraw_probe() {
    WIDGET_CLOSED.with(|c| c.set(true));
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let (mut cx, window, _dir) = open_shell(seed_shapes());
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    let at = point(px(130.), px(332.));
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
        window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
    }).unwrap();
    drain(&mut cx);
    for _ in 0..20 {
        display_tick(window, &mut cx);
    }
    spans.reset();
    let mut ms = Vec::new();
    for _ in 0..300 {
        let started = Instant::now();
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        ms.push(started.elapsed().as_secs_f64() * 1e3);
    }
    println!("[lag] refresh renders: {}", spans.top(12));
    let mut sorted = ms.clone();
    sorted.sort_by(f64::total_cmp);
    println!("[lag-min] {:.3} {:.3}", sorted[0], sorted[sorted.len() / 10]);
    summary("refresh frame (settled board)", &ms);
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2555 (the PR gate, machine-independent): a board switch from the
/// rail lays out a bounded number of genUI surfaces. Every issue row used to
/// mount two invisible Selects (Priority, Status) under its chips, ~95
/// surface layouts in a 1600×1000 switch frame; they mount when a press arms
/// them now, and the chip still opens its popup (a press and release in one
/// dispatch, or with frames between them).
#[test]
fn board_switch_mounts_no_row_selects() {
    if !gpu_or_skip("board_switch_mounts_no_row_selects") {
        return;
    }
    WIDGET_CLOSED.with(|c| c.set(true));
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let (mut cx, window, _dir) = open_shell(seed_shapes_of(120, 20));
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    let down = |cx: &mut HeadlessAppContext, at: gpui::Point<gpui::Pixels>| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
            window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
        })
        .unwrap();
        drain(cx);
    };
    let up = |cx: &mut HeadlessAppContext, at: gpui::Point<gpui::Pixels>| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
        })
        .unwrap();
        drain(cx);
    };
    let rows = [point(px(130.), px(332.)), point(px(130.), px(360.))];
    let mut layouts = Vec::new();
    for k in 0..6 {
        spans.reset();
        down(&mut cx, rows[k % 2]);
        up(&mut cx, rows[k % 2]);
        if spans.entries("frame.prepaint") == 0 {
            frame(window, &mut cx);
        }
        layouts.push(spans.entries("eui.layout"));
        for _ in 0..20 {
            display_tick(window, &mut cx);
        }
    }
    println!("[lag] genUI surface layouts per board switch: {layouts:?}");
    assert!(layouts.iter().all(|n| *n <= 32), "a board switch laid out {layouts:?} genUI surfaces (cap 32; every row mounting its Selects: ~150)");

    // The first row's Status chip opens its popup: pressed and released in
    // one dispatch (it mounts, then opens), then with frames between.
    let image = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.render_to_image()).unwrap().expect("a frame's pixels");
    let chip = point(px(433.), px(148.));
    for split in [false, true] {
        let before = image(&mut cx);
        down(&mut cx, chip);
        if split {
            for _ in 0..3 {
                display_tick(window, &mut cx);
            }
        }
        up(&mut cx, chip);
        for _ in 0..10 {
            display_tick(window, &mut cx);
        }
        let after = image(&mut cx);
        let changed = before.pixels().zip(after.pixels()).filter(|(a, b)| a != b).count();
        assert!(changed > 2_000, "the Status chip's popup did not open (split press {split}: {changed} pixels changed)");
        cx.update_window(window, |_, window, cx| window.dispatch_keystroke(Keystroke::parse("escape").unwrap(), cx)).unwrap();
        for _ in 0..20 {
            display_tick(window, &mut cx);
        }
        let closed = image(&mut cx);
        let left = before.pixels().zip(closed.pixels()).filter(|(a, b)| a != b).count();
        assert!(left < changed / 4, "the popup did not close (split press {split}: {left} pixels differ)");
    }
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2555 (the PR gate, machine-independent): a board frame mounts no
/// closed assignee picker. Every issue row's assignee chip mounted a whole
/// search picker (its items, filter field and popover) each frame; it
/// mounts open on a press now, and drops back to the chip as it closes.
#[test]
fn board_frames_mount_no_closed_assignee_picker() {
    if !gpu_or_skip("board_frames_mount_no_closed_assignee_picker") {
        return;
    }
    WIDGET_CLOSED.with(|c| c.set(true));
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let (mut cx, window, _dir) = open_shell(seed_shapes_of(120, 20));
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    let press = |cx: &mut HeadlessAppContext, at: gpui::Point<gpui::Pixels>| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
            window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
            window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
        })
        .unwrap();
        drain(cx);
    };
    // On Board 0, the first row's assignee chip opens its picker, Escape
    // closes it, and the next press opens it again.
    press(&mut cx, point(px(130.), px(332.)));
    for _ in 0..20 {
        display_tick(window, &mut cx);
    }
    let image = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.render_to_image()).unwrap().expect("a frame's pixels");
    let chip = point(px(1539.), px(148.));
    for round in 0..2 {
        let before = image(&mut cx);
        press(&mut cx, chip);
        for _ in 0..10 {
            display_tick(window, &mut cx);
        }
        let after = image(&mut cx);
        if let Some(dir) = std::env::var_os("EXP_LAG_SHOTS") {
            after.save(std::path::Path::new(&dir).join(format!("assignee-open-{round}.png"))).expect("the PNG");
        }
        let changed = before.pixels().zip(after.pixels()).filter(|(a, b)| a != b).count();
        assert!(changed > 2_000, "round {round}: the assignee chip's picker did not open ({changed} pixels changed)");
        cx.update_window(window, |_, window, cx| window.dispatch_keystroke(Keystroke::parse("escape").unwrap(), cx)).unwrap();
        for _ in 0..20 {
            display_tick(window, &mut cx);
        }
        let closed = image(&mut cx);
        let left = before.pixels().zip(closed.pixels()).filter(|(a, b)| a != b).count();
        assert!(left < changed / 4, "round {round}: the picker did not close ({left} pixels differ)");
        spans.reset();
        frame(window, &mut cx);
        assert_eq!(spans.entries("picker.search"), 0, "round {round}: the closed picker stayed mounted");
    }
    let rows = [point(px(130.), px(332.)), point(px(130.), px(360.))];
    let mut mounted = Vec::new();
    for k in 0..4 {
        spans.reset();
        press(&mut cx, rows[k % 2]);
        frame(window, &mut cx);
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        mounted.push((spans.entries("frame.prepaint"), spans.entries("picker.search")));
        for _ in 0..20 {
            display_tick(window, &mut cx);
        }
    }
    println!("[lag] (frames, search pickers mounted) per board switch: {mounted:?}");
    assert!(mounted.iter().all(|(frames, pickers)| *frames >= 2 && *pickers == 0), "board frames mounted closed assignee pickers: {mounted:?}");

    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2555 (the PR gate, machine-independent): a board switch from the
/// rail re-selects its rows from the last gathered input: no rail gather
/// in the click's frame, and the rows equal what a whole derive shows.
#[test]
fn board_switch_reselects_the_rail_without_a_gather() {
    if !gpu_or_skip("board_switch_reselects_the_rail_without_a_gather") {
        return;
    }
    WIDGET_CLOSED.with(|c| c.set(true));
    // #EXP-2849: a new wall-clock minute derives the rows whole (their
    // relative times); a run that crossed one between two switches
    // gathered on the second ("1 rail gathers, 0 re-selects").
    let minute = crate::session_data::now_ms() / 60_000;
    crate::sidebar::RAIL_MINUTE.with(|m| m.set(Some(minute)));
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let (mut cx, window, _dir) = open_shell(seed_shapes_of(120, 20));
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    let rows = [point(px(130.), px(332.)), point(px(130.), px(360.))];
    let mut selected = Vec::new();
    for k in 0..6 {
        spans.reset();
        let at = rows[k % 2];
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
            window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
            window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
        })
        .unwrap();
        drain(&mut cx);
        if spans.entries("frame.prepaint") == 0 {
            frame(window, &mut cx);
        }
        let (gathers, selects) = (spans.entries("rail.gather"), spans.entries("rail.select"));
        assert_eq!((gathers, selects), (0, 1), "board switch {k}: {gathers} rail gathers, {selects} re-selects (a whole derive per switch gathered every team's rows)");
        let (shown, derived) = cx.update(|cx| crate::shell_regions::rail_rows_and_full_derive(window.window_id(), cx)).expect("the rail's rows");
        assert!(shown == derived, "board switch {k}: the re-selected rows differ from a whole derive");
        let flagged: Vec<String> = shown["tree"].as_array().into_iter().flatten().filter(|row| row["selected"] == true).map(|row| row["id"].as_str().unwrap_or_default().to_string()).collect();
        selected.push(flagged);
        for _ in 0..20 {
            display_tick(window, &mut cx);
        }
    }
    println!("[lag] selected rail rows per board switch: {selected:?}");
    assert!(selected.iter().all(|s| s.len() == 1) && selected[0] != selected[1] && selected[0] == selected[2], "one selected row, flipping with each switch: {selected:?}");
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// The bench's window as an image (headless).
fn shot(window: AnyWindowHandle, cx: &mut HeadlessAppContext) -> image::RgbaImage {
    cx.update_window(window, |_, window, _| window.render_to_image()).unwrap().expect("a frame's pixels")
}

/// The changed pixels between two frames: (count, bounding box in logical px).
fn changed(a: &image::RgbaImage, b: &image::RgbaImage, scale: f32) -> (usize, Option<(f32, f32, f32, f32)>) {
    let (mut n, mut x0, mut y0, mut x1, mut y1) = (0, u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in a.enumerate_pixels() {
        if b.get_pixel(x, y) != p {
            n += 1;
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    (n, (n > 0).then(|| (x0 as f32 / scale, y0 as f32 / scale, x1 as f32 / scale, y1 as f32 / scale)))
}

/// #EXP-2555 (review of the lazy row Selects): the FIRST press on a row's
/// Status / Priority chip, press → the frame its popup shows in: the time
/// and the frames, a fresh row each press (its Select never mounted).
#[test]
#[ignore = "a release probe: run with --ignored --nocapture"]
fn chip_press_probe() {
    WIDGET_CLOSED.with(|c| c.set(true));
    println!("[lag] stress: {} busy threads", stress());
    let (spans, _spans) = crate::span_clock::SpanClock::install();
    let (mut cx, window, _dir) = open_shell(seed_shapes());
    let scale = cx.update_window(window, |_, window, _| window.scale_factor()).unwrap();
    let press = |cx: &mut HeadlessAppContext, at: gpui::Point<gpui::Pixels>| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
            window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
            window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
        })
        .unwrap();
    };
    let mut ms = Vec::new();
    let mut frames_to_popup = Vec::new();
    for round in 0..4 {
        // A fresh board each round: no row's Select mounted.
        let board = [point(px(130.), px(332.)), point(px(130.), px(360.))][round % 2];
        press(&mut cx, board);
        for _ in 0..40 {
            display_tick(window, &mut cx);
        }
        for k in 0..18 {
            let chip = point(px(if k % 2 == 0 { 433. } else { 337. }), px(148. + 40. * k as f32));
            // The pointer rests on the chip first (its hover is not the press).
            cx.update_window(window, |_, window, cx| {
                window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: chip, pressed_button: None, modifiers: Modifiers::default() }), cx);
            })
            .unwrap();
            for _ in 0..20 {
                display_tick(window, &mut cx);
            }
            let before = shot(window, &mut cx);
            // The frames' work only: the readbacks between them are not timed.
            let mut spent = Duration::ZERO;
            let mut mark = Instant::now();
            press(&mut cx, chip);
            drain(&mut cx);
            let mut shown = None;
            for f in 1..=6 {
                let drawn = frames(&spans);
                cx.update_window(window, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
                if frames(&spans) == drawn {
                    frame(window, &mut cx);
                }
                spent += mark.elapsed();
                let (n, _) = changed(&before, &shot(window, &mut cx), scale);
                if n > 2_000 {
                    shown = Some(f);
                    break;
                }
                // The next display tick.
                mark = Instant::now();
                cx.advance_clock(Duration::from_micros(16_667));
                drain(&mut cx);
            }
            let Some(f) = shown else { panic!("round {round} chip {k}: no popup in 6 frames") };
            ms.push(spent.as_secs_f64() * 1e3);
            frames_to_popup.push(f);
            cx.update_window(window, |_, window, cx| window.dispatch_keystroke(Keystroke::parse("escape").unwrap(), cx)).unwrap();
            for _ in 0..20 {
                display_tick(window, &mut cx);
            }
        }
    }
    println!("[lag] first chip press: frames until the popup shows: {frames_to_popup:?}");
    summary("first chip press (press → the popup's frame)", &ms);
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2700: with nothing focused (a row press focuses nothing), Tab walks
/// the window's tab stops into the board: it reaches the first row's chips,
/// and Enter and Space on one open its Select; Shift-Tab walks back.
#[test]
fn tab_reaches_a_row_chip_and_enter_opens_it() {
    if !gpu_or_skip("tab_reaches_a_row_chip_and_enter_opens_it") {
        return;
    }
    WIDGET_CLOSED.with(|c| c.set(true));
    let (mut cx, window, _dir) = open_shell(seed_shapes_of(120, 20));
    let scale = cx.update_window(window, |_, window, _| window.scale_factor()).unwrap();
    let at = point(px(130.), px(332.));
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
        window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
        window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: point(px(1500.), px(60.)), pressed_button: None, modifiers: Modifiers::default() }), cx);
    })
    .unwrap();
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    let key = |cx: &mut HeadlessAppContext, k: &'static str| {
        cx.update_window(window, |_, window, cx| window.dispatch_keystroke(Keystroke::parse(k).unwrap(), cx)).unwrap();
        for _ in 0..20 {
            display_tick(window, cx);
        }
    };
    let focused = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, cx| window.focused(cx)).unwrap();
    assert!(focused(&mut cx).is_none(), "the board press focused something: the case under test is a Tab with nothing focused");
    // Shift-Tab from nothing lands on the last stop, Tab from there wraps on.
    key(&mut cx, "shift-tab");
    assert!(focused(&mut cx).is_some(), "Shift-Tab with nothing focused focused nothing");
    cx.update_window(window, |_, window, cx| window.blur(cx)).unwrap();
    for _ in 0..20 {
        display_tick(window, &mut cx);
    }
    let mut chip = None;
    for tab in 0..300 {
        let before = shot(window, &mut cx);
        key(&mut cx, "tab");
        let after = shot(window, &mut cx);
        let Some((x0, y0, x1, y1)) = changed(&before, &after, scale).1 else { continue };
        // The ring on one of the first row's chips (Priority, Status).
        if y0 >= 125. && y1 <= 172. && x0 >= 215. && x1 < 470. {
            chip = Some((tab, after, focused(&mut cx)));
            break;
        }
    }
    let Some((tab, ring, handle)) = chip else { panic!("300 Tabs never focused a row chip of the board") };
    // The frames themselves, for a person to look at (opt-in).
    let keep = std::env::var_os("EXP_KEYBOARD_SHOTS").map(std::path::PathBuf::from);
    if let Some(dir) = &keep {
        ring.save(dir.join("focused-chip.png")).unwrap();
    }
    for activation in ["enter", "space"] {
        key(&mut cx, activation);
        let open = shot(window, &mut cx);
        if let Some(dir) = &keep {
            open.save(dir.join(format!("{activation}-opened.png"))).unwrap();
        }
        let (n, _) = changed(&ring, &open, scale);
        assert!(n > 2_000, "{activation} on the row chip at tab stop {tab} opened no Select ({n} pixels changed)");
        key(&mut cx, "escape");
        // Back on the chip for the next key.
        if focused(&mut cx) != handle {
            if let Some(handle) = handle.clone() {
                cx.update_window(window, |_, window, cx| window.focus(&handle, cx)).unwrap();
                for _ in 0..20 {
                    display_tick(window, &mut cx);
                }
            }
        }
    }
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #EXP-2555 (review): Tab walks the board's first row; Enter on each stop
/// there: does a Select popup open.
#[test]
#[ignore = "a release probe: run with --ignored --nocapture"]
fn chip_keyboard_probe() {
    WIDGET_CLOSED.with(|c| c.set(true));
    let (mut cx, window, _dir) = open_shell(seed_shapes_of(120, 20));
    let scale = cx.update_window(window, |_, window, _| window.scale_factor()).unwrap();
    let at = point(px(130.), px(332.));
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
        window.dispatch_event(PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
        // The pointer leaves the window's interactive parts.
        window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: point(px(1500.), px(60.)), pressed_button: None, modifiers: Modifiers::default() }), cx);
    })
    .unwrap();
    for _ in 0..40 {
        display_tick(window, &mut cx);
    }
    let key = |cx: &mut HeadlessAppContext, k: &'static str| {
        cx.update_window(window, |_, window, cx| window.dispatch_keystroke(Keystroke::parse(k).unwrap(), cx)).unwrap();
        for _ in 0..20 {
            display_tick(window, cx);
        }
    };
    let mut opened = Vec::new();
    for tab in 0..200 {
        let before = shot(window, &mut cx);
        key(&mut cx, "tab");
        let after = shot(window, &mut cx);
        let (_, bbox) = changed(&before, &after, scale);
        let Some((x0, y0, x1, y1)) = bbox else { continue };
        // The ring moved into the main pane: where it sits now (both rings
        // changed: take the part in the first row band).
        let in_row = y0 >= 125. && y1 <= 172. && x0 >= 215.;
        if std::env::var_os("EXP_PROBE_ALL_TABS").is_some() || in_row { println!("[lag] tab {tab}: changed {x0:.0},{y0:.0} – {x1:.0},{y1:.0}{}", if in_row { " (first row)" } else { "" }); }
        if in_row && x1 < 470. {
            key(&mut cx, "enter");
            let (n, popup) = changed(&after, &shot(window, &mut cx), scale);
            println!("[lag] tab {tab}: enter changed {n} px {popup:?}");
            if n > 2_000 {
                opened.push(tab);
                key(&mut cx, "escape");
            }
        }
        if y0 > 172. && x0 >= 215. && x0 < 1500. && !opened.is_empty() {
            break;
        }
    }
    println!("[lag] keyboard: Enter opened a popup at tab stops {opened:?}");
    std::mem::forget(cx);
    std::mem::forget(_dir);
}

/// #PERF-32 (dev only, `EXP_BENCH_GDB=<dir>`): while a guard lives and its
/// stretch passes `EXP_BENCH_GDB_MS` (250 ms), gdb samples every thread's stack into `<dir>`
/// (the work the headless dispatcher runs inline carries no span). Needs
/// gdb; the process lets any tracer attach (`PR_SET_PTRACER`).
pub(crate) struct SlowProbe(bool);

static SLOW_ARMED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SLOW_SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SLOW_LABEL: std::sync::Mutex<&'static str> = std::sync::Mutex::new("");

fn wall_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

pub(crate) fn slow_probe(label: &'static str) -> SlowProbe {
    use std::sync::atomic::Ordering;
    static WATCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *WATCH.get_or_init(|| {
        let Some(dir) = std::env::var_os("EXP_BENCH_GDB").map(std::path::PathBuf::from) else { return false };
        std::fs::create_dir_all(&dir).expect("the gdb dir");
        #[cfg(target_os = "linux")]
        unsafe { libc::prctl(libc::PR_SET_PTRACER, -1i64 as libc::c_ulong, 0, 0, 0) };
        let threshold: u64 = std::env::var("EXP_BENCH_GDB_MS").ok().and_then(|ms| ms.parse().ok()).unwrap_or(250);
        std::thread::spawn(move || {
            let mut fired = 0;
            loop {
                std::thread::sleep(Duration::from_millis(20));
                let start = SLOW_ARMED.load(Ordering::Relaxed);
                let serial = SLOW_SERIAL.load(Ordering::Relaxed);
                if start == 0 || fired == serial || wall_ms().saturating_sub(start) < threshold {
                    continue;
                }
                fired = serial;
                let label = *SLOW_LABEL.lock().unwrap();
                let file = dir.join(format!("{serial:05}-{label}.txt"));
                let _ = std::process::Command::new("gdb")
                    .args(["-p", &std::process::id().to_string(), "-batch", "-nx", "-ex", "set pagination off", "-ex", "thread apply all bt 60"])
                    .stdout(std::fs::File::create(&file).unwrap())
                    .stderr(std::process::Stdio::null())
                    .status();
            }
        });
        true
    });
    if on {
        *SLOW_LABEL.lock().unwrap() = label;
        SLOW_SERIAL.fetch_add(1, Ordering::Relaxed);
        SLOW_ARMED.store(wall_ms(), Ordering::Relaxed);
    }
    SlowProbe(on)
}

impl Drop for SlowProbe {
    fn drop(&mut self) {
        if self.0 {
            SLOW_ARMED.store(0, std::sync::atomic::Ordering::Relaxed);
        }
    }
}
