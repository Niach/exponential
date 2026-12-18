//! #EXP-2818 × #EXP-2805: the eDE VM check of screen memory's yes as a run
//! reaches it after #290: the crate's REAL `grant` (the reader mark, then
//! the LOCAL endpoint), `get_screenshots` called by real processes
//! (python3) of a run's own process tree (started as the engine starts an
//! agent) or outside every run, the peer resolver the host installs, the
//! real gate. The store is the crate's own running memory (`start_inner`)
//! filled by a fake capturer over the desktop's real window list, paused
//! (the hotkey) before anything is asked. Ignored; run inside the eDE VM
//! as the seated person with `E2804_DIR` (epilot's `vm_run` protocol:
//! `WANT <n> <action>` lines, here on stderr like `vm`'s, the host answers
//! at the VM's own keyboard, touching `done-<n>`; `RESULT` lines). This
//! file writes nothing (the crate's no-write guard): the client is python
//! inline, its reply on stdout. Never on a person's live session.

use std::path::{Path, PathBuf};
use std::process::Command;

use eagent::engine::transport::{spawn_lines, ChildLines, StderrPolicy};
use eagent::spawn::SpawnSpec;
use epilot::Opener;

use super::*;

const T: Duration = Duration::from_secs(120);

struct Steps {
    dir: PathBuf,
    n: std::cell::Cell<u32>,
    failed: std::cell::Cell<bool>,
}

impl Steps {
    fn line(&self, text: &str) {
        eprintln!("{text}");
    }

    /// Ask the host for `action`; `wait` = until it touched `done-<n>`.
    fn want(&self, action: &str, wait: bool) {
        self.n.set(self.n.get() + 1);
        let n = self.n.get();
        self.line(&format!("WANT {n} {action}"));
        if wait {
            let deadline = Instant::now() + T;
            while !self.dir.join(format!("done-{n}")).exists() {
                assert!(Instant::now() < deadline, "the host never did step {n}");
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }

    fn result(&self, case: &str, ok: bool, said: &str) {
        if !ok {
            self.failed.set(true);
        }
        self.line(&format!("RESULT {} | {case} | {}", if ok { "PASS" } else { "FAIL" }, said.replace('\n', " ")));
    }
}

fn session(n: u32) -> String {
    format!("00000000-0000-4000-8818-{:06}{:06}", std::process::id() % 1_000_000, n)
}

/// A run's agent as the engine starts it (registered with its process tree).
fn run(session: &str, script: &str) -> ChildLines {
    let spec = SpawnSpec::new("sh").args(["-c", script]).env(eagent::run_scope::SESSION_ENV, session).env(CLIENT_ENV, CLIENT);
    spawn_lines(&spec, StderrPolicy::Log).expect("sh spawns")
}

/// `script` in a process that is NO run's descendant (double-forked away).
fn outsider(script: &str, out: &Path) -> String {
    let wrapped = format!("( sleep 0.5; {{ {script}; }} > '{}.tmp' 2>&1; mv '{0}.tmp' '{0}' ) &", out.display());
    assert!(Command::new("sh").args(["-c", &wrapped]).env(CLIENT_ENV, CLIENT).status().unwrap().success());
    let deadline = Instant::now() + T;
    while !out.exists() {
        assert!(Instant::now() < deadline, "the outsider never answered");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::read_to_string(out).unwrap().trim().to_string()
}

const CLIENT_ENV: &str = "E2818_CLIENT";

/// One `tools/call` of `argv[2]` (arguments `argv[3]`, JSON) on `argv[1]`
/// as an MCP client would (`python3 -c "$E2818_CLIENT" …`): prints one
/// line, `{"status": <HTTP status>, "body": <the reply>}`.
const CLIENT: &str = r#"import sys, json, urllib.request, urllib.error
body = json.dumps({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":sys.argv[2],"arguments":json.loads(sys.argv[3])}}).encode()
req = urllib.request.Request(sys.argv[1], data=body, method="POST", headers={"Content-Type": "application/json", "Accept": "application/json, text/event-stream"})
try:
    with urllib.request.urlopen(req, timeout=110) as r:
        status, text = r.status, r.read()
except urllib.error.HTTPError as e:
    status, text = e.code, e.read()
print(json.dumps({"status": status, "body": text.decode("utf-8", "replace")}), flush=True)
"#;

/// What one call returned: HTTP status, the frames' stamps, the refusal
/// text (an `isError` result), how long it took.
struct Reply {
    status: String,
    stamps: Vec<i64>,
    refusal: Option<String>,
    took: Duration,
}

impl Reply {
    fn said(&self) -> String {
        match (&self.refusal, self.status.as_str()) {
            (_, status) if status != "200" => format!("HTTP {status} after {:?}", self.took),
            (Some(refusal), _) => format!("refused \"{}\" after {:?}", refusal.chars().take(140).collect::<String>(), self.took),
            (None, _) => format!("{} frames {:?} after {:?}", self.stamps.len(), self.stamps.iter().map(|at| tool::rfc3339(*at)).collect::<Vec<_>>(), self.took),
        }
    }

    fn frames(&self) -> bool {
        self.status == "200" && self.refusal.is_none() && !self.stamps.is_empty()
    }
}

/// The client's one line.
fn parse_line(line: &str, took: Duration) -> Reply {
    let printed: Value = serde_json::from_str(line.trim()).unwrap_or(Value::Null);
    let status = printed["status"].as_u64().map_or_else(|| format!("?{}", line.chars().take(140).collect::<String>()), |status| status.to_string());
    parse(status, printed["body"].as_str().unwrap_or_default(), took)
}

fn parse(status: String, body: &str, took: Duration) -> Reply {
    // Plain JSON or an SSE `data:` line.
    let reply = body
        .lines()
        .map(|line| line.strip_prefix("data:").unwrap_or(line).trim())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|value| value.get("result").is_some() || value.get("error").is_some())
        .unwrap_or(Value::Null);
    let result = &reply["result"];
    let content = result["content"].as_array().cloned().unwrap_or_default();
    if result["isError"] == true || !content.iter().any(|item| item["type"] == "image") {
        let text = content.first().and_then(|item| item["text"].as_str()).map(str::to_string).or_else(|| reply["error"]["message"].as_str().map(str::to_string));
        return Reply { status, stamps: Vec::new(), refusal: Some(text.unwrap_or_else(|| body.chars().take(140).collect())), took };
    }
    // Each image follows its line, "<RFC 3339> · <app> — <title>".
    let stamps = content
        .iter()
        .filter_map(|item| item["text"].as_str())
        .filter_map(|line| line.split(" · ").next())
        .filter_map(|stamp| chrono::DateTime::parse_from_rfc3339(stamp).ok())
        .map(|stamp| stamp.timestamp_millis())
        .collect();
    Reply { status, stamps, refusal: None, took }
}

struct Rig {
    dir: PathBuf,
    calls: std::cell::Cell<u32>,
}

fn script(url: &str, tool: &str, arguments: &str) -> String {
    format!("python3 -c \"$E2818_CLIENT\" '{url}' '{tool}' '{arguments}'")
}

impl Rig {
    /// `tool` on `url` from a process of `session`'s run tree.
    fn from_run(&self, session: &str, url: &str, tool: &str, arguments: &str) -> Reply {
        let at = Instant::now();
        let child = run(session, &format!("{}; sleep 2", script(url, tool, arguments)));
        let line = child.lines.recv_timeout(T).expect("the run's call returns");
        parse_line(&line, at.elapsed())
    }

    /// `tool` on `url` from a process outside every run's tree (its line
    /// lands in `E2804_DIR/outsider-<n>`, through the shell).
    fn from_outside(&self, url: &str, tool: &str, arguments: &str) -> Reply {
        self.calls.set(self.calls.get() + 1);
        let out = self.dir.join(format!("outsider-{}", self.calls.get()));
        let at = Instant::now();
        let line = outsider(&script(url, tool, arguments), &out);
        parse_line(&line, at.elapsed())
    }
}

/// What `attach_screen` / `attach_computer` give the run on Linux for a
/// local grant: the loopback URL with the run's own path, no header.
fn run_url(url: &str, token: &str) -> String {
    match emcp::local::run_endpoint(url, token) {
        Some(emcp::local::RunEndpoint::Http(url)) => url,
        other => panic!("not a Linux local grant: {url} → {other:?}"),
    }
}

/// The host's peer resolver (`coding::mcp_servers::install_peer_resolver`).
fn install_peer_resolver() {
    emcp::local::set_resolver(|pid| eagent::run_peers::session_of(pid).and_then(|session| emcp::SessionId::new(session).ok()));
    emcp::local::set_socket_resolver(|inode| {
        let (pid, session) = eagent::run_peers::holder_of_socket(inode)?;
        Some((pid, emcp::SessionId::new(session).ok()?))
    });
}

fn own_turn(session: &str) {
    epilot::turn_prompt(session, Opener::Own);
    epilot::turn_started(session);
}

fn stored() -> usize {
    crate::RUNNING.lock().unwrap().as_ref().map(|memory| memory.store.lock().unwrap().frames(i64::MIN, i64::MAX).len()).unwrap_or(0)
}

const SHOTS: &str = "get_screenshots";
const PERSON: &str = r#"{"screen":"person"}"#;

#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_screen_memory_over_the_local_endpoint() {
    let steps = Steps { dir: PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR")), n: Default::default(), failed: Default::default() };
    let dir = steps.dir.clone();
    let rig = Rig { dir: dir.clone(), calls: Default::default() };
    install_peer_resolver();
    let fast = Duration::from_secs(3);
    // What the VM's desktop holds for this app's `screenMemoryRead`: `on`,
    // or anything else = not allowed (a desktop without the grants store).
    let allowed = std::env::var("E2818_PERMISSION").is_ok_and(|state| state == "on");
    // Only run g's question for the LIVE screen raises a prompt.
    steps.line("PROMPTS 1");

    // The crate's own running memory, filled by a fake capturer over the
    // desktop's real window list (a synthetic focus when nothing is
    // focused: the VM's empty desktop would pause it), then paused by the
    // hotkey: every stored frame is from before anything is asked.
    let filled_from = engine::now_ms();
    let started = crate::start_inner(
        // Its data dir holds no frame (an older build's store is purged).
        dir.clone(),
        crate::ticket(),
        || Ok(Box::new(FakeCapturer { seed: 7, grabs: Default::default() }) as Box<dyn Capturer>),
        Box::new(|| {
            epilot::visible::screen_look().map(|mut look| {
                if look.view.focused.is_none() {
                    if let Some(&display) = look.view.work.first() {
                        look.view.focused = Some(window_on(display, "VM check", "screen memory"));
                    }
                }
                look.windows.clear();
                look
            })
        }),
        Box::new(epilot::visible::display_epoch),
        // The store is filled whatever the desktop holds: the rows below
        // are about who reads it.
        Box::new(|| epilot::ScreenCapture::Keep),
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while stored() < 5 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    crate::set_hotkey_paused(true);
    std::thread::sleep(Duration::from_millis(1500));
    let filled_to = engine::now_ms();
    let frames = stored();
    steps.result(
        "S the store: the crate's running memory, fake capturer, real window list",
        started.is_ok() && frames >= 5,
        &format!("start {started:?}; {frames} frames between {} and {}; view now {:?}", tool::rfc3339(filled_from), tool::rfc3339(filled_to), epilot::screen_view()),
    );
    std::thread::sleep(Duration::from_millis(1500));

    // The reader: the crate's REAL grant (mark first, then the local endpoint).
    let m = session(1);
    epilot::set_run_origin(&m, "from your account (VM check, screen memory)", true);
    let grant = crate::grant(&m, &m, false).expect("a screen-memory grant");
    let url_m = run_url(&grant.url, &grant.token);
    own_turn(&m);
    steps.result("b0 the reader's grant is the LOCAL endpoint; the run's URL carries no token", grant.url.starts_with(emcp::local::URL_PREFIX) && !url_m.contains(&grant.token), &format!("grant {} / run url {url_m}", grant.url));

    // b: a process of the reader's tree: by the app's permission, never a
    // prompt; the frames are from before the read.
    let reads = |reply: &Reply| if allowed { reply.frames() } else { reply.stamps.is_empty() && reply.refusal.as_deref().is_some_and(|refusal| refusal.contains("No stored screenshot was read")) };
    let asked_at = engine::now_ms();
    let first = rig.from_run(&m, &url_m, SHOTS, "{}");
    let before = first.stamps.iter().all(|at| *at < asked_at && *at >= filled_from - 1000);
    steps.result(
        "b1 the reader's tree over the local endpoint: frames by the permission (refused without it), no prompt",
        reads(&first) && first.took < fast && before,
        &format!("permission on: {allowed}; asked at {}; {}", tool::rfc3339(asked_at), first.said()),
    );
    let again = rig.from_run(&m, &url_m, SHOTS, "{}");
    steps.result("b2 the reader's tree again: the same, no prompt", reads(&again) && again.took < fast, &again.said());
    let out = rig.from_outside(&url_m, SHOTS, "{}");
    steps.want("shot no-prompt-outsider", true);
    steps.result("b3 a process outside every run's tree on the reader's URL: no frame (401), no prompt", out.status == "401" && out.stamps.is_empty() && out.took < Duration::from_secs(10), &out.said());

    // g: a second run, NOT the reader, with a live-screen yes of its own.
    let g = session(2);
    epilot::set_run_origin(&g, "from your account (VM check, not the reader)", true);
    let space = epilot::grant_space(&g, "VM g", false).expect("a computer grant");
    let url_g = run_url(&space.url, &space.token);
    own_turn(&g);
    steps.want("allow", false);
    let live = rig.from_run(&g, &url_g, "use_screen", PERSON);
    let live_text = live.refusal.clone().unwrap_or_default();
    steps.result(
        "g0 run g's live-screen yes: the prompt (the host's picture), Allow",
        live.status == "200" && live_text.contains("You now work on the person's own screen") && live.took > fast,
        &format!("{} after {:?}: {}", live.status, live.took, live_text.chars().take(100).collect::<String>()),
    );
    let on_reader = rig.from_run(&g, &url_m, SHOTS, "{}");
    let base = url_m.rsplit_once('/').map(|(base, _)| base.to_string()).unwrap_or_default();
    let guessed = rig.from_run(&g, &format!("{base}/{}", emcp::local::run_path("not-a-grant")), SHOTS, "{}");
    let bare = rig.from_run(&g, &base, SHOTS, "{}");
    steps.want("shot no-prompt-g", true);
    let gate = epilot::screen_memory_gate(&g);
    steps.result(
        "g1 run g's tree on the screen-memory endpoint (the reader's URL, a guessed path, the bare URL): refused, no frame, no prompt; the reader's grant does not serve it",
        [&on_reader, &guessed, &bare].iter().all(|reply| reply.status == "401" && reply.stamps.is_empty() && reply.took < Duration::from_secs(10)),
        &format!("reader's URL {}; guessed {}; bare {}", on_reader.said(), guessed.said(), bare.said()),
    );
    steps.result(
        "g2 the gate itself for run g, with its live-screen yes and whatever the permission says: refused",
        gate.as_ref().is_err_and(|refusal| refusal.contains("was not handed")),
        &format!("{gate:?}"),
    );
    let still = rig.from_run(&m, &url_m, SHOTS, "{}");
    steps.result("g3 the reader reads as before: no prompt", reads(&still) && still.took < fast, &still.said());

    // f: Work screen = Agent space only: the reader's call is refused, no
    // prompt; a fresh reader's first call too.
    epilot::set_work_display(Some(epilot::work_screen::SPACE_PICK.to_string()));
    std::thread::sleep(Duration::from_millis(500));
    let held = rig.from_run(&m, &url_m, SHOTS, "{}");
    let f = session(3);
    epilot::set_run_origin(&f, "from your account (VM check, space only)", true);
    let grant_f = crate::grant(&f, &f, false).expect("a screen-memory grant");
    let url_f = run_url(&grant_f.url, &grant_f.token);
    own_turn(&f);
    let fresh = rig.from_run(&f, &url_f, SHOTS, "{}");
    steps.want("shot no-prompt-space", true);
    epilot::set_work_display(None);
    let space_only = |reply: &Reply| reply.status == "200" && reply.stamps.is_empty() && reply.refusal.as_deref().is_some_and(|refusal| refusal.contains("Agent space only")) && reply.took < fast;
    steps.result(
        "f Work screen = Agent space only: the reader and a fresh reader are refused, whatever the permission says, no prompt",
        space_only(&held) && space_only(&fresh),
        &format!("reader {}; fresh reader {}", held.said(), fresh.said()),
    );

    for session in [&m, &f] {
        epilot::turn_ended(session);
        crate::revoke(session);
    }
    epilot::turn_ended(&g);
    epilot::revoke(&g);
    epilot::close_space(&g);
    crate::stop(true);
    epilot::shutdown();
    steps.line("END");
    assert!(!steps.failed.get(), "a case failed: see RESULT lines");
}
