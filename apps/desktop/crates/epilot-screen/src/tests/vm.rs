//! #EXP-2818: the real run of screen memory's read permission in the eDE VM (never a
//! person's live session). Ignored; run inside the VM as the seated person
//! (`systemd-run --user`) under a binary the desktop's policy names
//! computer use, with `E2804_DIR` a directory the host reads: the same rig
//! as `epilot`'s `vm_run` (`WANT <n> <action>` lines, here on stderr,
//! the host answers at the VM's own keyboard and touches `done-<n>`). A
//! store filled through [`Memory`] by a fake capturer BEFORE anything
//! reads; `get_screenshots` through the endpoint with the real gate
//! ([`epilot::screen_memory_gate`]). Each case's outcome is a `RESULT` line.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32};

use super::*;

struct Run {
    dir: PathBuf,
    step: AtomicU32,
    failed: AtomicBool,
}

impl Run {
    /// A line for the host: on stderr, which the host reads from the run's
    /// log (this crate writes nothing to disk, its gate test included).
    fn line(&self, text: &str) {
        eprintln!("{text}");
    }

    fn want(&self, action: &str, wait: bool) {
        let n = self.step.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = std::fs::remove_file(self.dir.join(format!("done-{n}")));
        self.line(&format!("WANT {n} {action}"));
        if wait {
            let deadline = Instant::now() + Duration::from_secs(120);
            while !self.dir.join(format!("done-{n}")).exists() {
                assert!(Instant::now() < deadline, "the host never did step {n}");
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }

    fn result(&self, case: &str, ok: bool, said: &str) {
        if !ok {
            self.failed.store(true, Ordering::SeqCst);
        }
        self.line(&format!("RESULT {} | {case} | {}", if ok { "PASS" } else { "FAIL" }, said.replace('\n', " ")));
    }
}

/// What one `get_screenshots` call returned: the frames' stamps (Unix ms,
/// to the second), or the refusal it read; and how long it took.
struct Read {
    stamps: Vec<i64>,
    refusal: Option<String>,
    took: Duration,
}

impl Read {
    fn said(&self) -> String {
        match &self.refusal {
            Some(refusal) => format!("refused \"{refusal}\" after {:?}", self.took),
            None => format!("{} frames {:?} after {:?}", self.stamps.len(), self.stamps.iter().map(|at| tool::rfc3339(*at)).collect::<Vec<_>>(), self.took),
        }
    }
}

fn read(client: &emcp::Client) -> Read {
    let at = Instant::now();
    let reply = client.call("get_screenshots", json!({}), Duration::from_secs(90)).unwrap();
    let took = at.elapsed();
    let content = reply["content"].as_array().cloned().unwrap_or_default();
    if reply["isError"] == true || !content.iter().any(|item| item["type"] == "image") {
        return Read { stamps: Vec::new(), refusal: Some(content.first().and_then(|item| item["text"].as_str()).unwrap_or_default().to_string()), took };
    }
    // Each image follows its line, "<RFC 3339> · <app> — <title>".
    let stamps = content
        .iter()
        .filter_map(|item| item["text"].as_str())
        .filter_map(|line| line.split(" · ").next())
        .filter_map(|stamp| chrono::DateTime::parse_from_rfc3339(stamp).ok())
        .map(|stamp| stamp.timestamp_millis())
        .collect();
    Read { stamps, refusal: None, took }
}

#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_screen_memory_frames() {
    let dir = PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR"));
    let run = Run { dir, step: AtomicU32::new(0), failed: AtomicBool::new(false) };
    let fast = Duration::from_secs(2);
    // What the VM's desktop holds for this app's `screenMemoryRead`: `on`,
    // or anything else = not allowed (a desktop without the grants store).
    let allowed = std::env::var("E2818_PERMISSION").is_ok_and(|state| state == "on");
    run.line("PROMPTS 0");

    // The store, filled BEFORE anything reads; the capture stops, the
    // frames stay with the store.
    let filled_from = engine::now_ms();
    let rig = rig(100);
    wait_until(|| count(&rig.memory) >= 8);
    let store = rig.memory.store.clone();
    rig.memory.stop();
    let frames = store.lock().unwrap().frames(i64::MIN, i64::MAX).len();
    let filled_to = engine::now_ms();
    std::thread::sleep(Duration::from_millis(1500));
    let server = server::serve(
        Arc::new(move |name: &str, arguments: &Value| tool::call(Some(&store), name, arguments, engine::now_ms(), &[1, 2])),
        Arc::new(epilot::screen_memory_gate),
    )
    .unwrap();
    let connect = |session: &str| server::tests::client(server.url(), server.grant(&emcp::SessionId::new(session).unwrap(), "Your Assistant").as_str()).unwrap();
    eprintln!("store: {frames} frames between {} and {}", tool::rfc3339(filled_from), tool::rfc3339(filled_to));

    // a: the reader reads by the app's permission; nothing is ever asked.
    let m = "e2818-vm-m";
    epilot::set_screen_memory_reader(m, m, false);
    let reader = connect(m);
    let asked_at = engine::now_ms();
    let first = read(&reader);
    let again = read(&reader);
    if allowed {
        let before = !first.stamps.is_empty() && first.stamps.iter().all(|at| *at < asked_at && *at >= filled_from - 1000);
        run.result("a permission on: get_screenshots returns the kept frames, no prompt, every time", first.refusal.is_none() && first.took < fast && before && again.refusal.is_none() && again.took < fast, &format!("{} / again {}", first.said(), again.said()));
    } else {
        let refused = |read: &Read| read.refusal.as_deref().is_some_and(|said| said.contains("No stored screenshot was read")) && read.took < fast;
        run.result("a permission not held: no frame, no prompt, every time", refused(&first) && refused(&again), &format!("{} / again {}", first.said(), again.said()));
    }

    // n: a session that was not handed screen memory, on a token of its own.
    let stranger = read(&connect("e2818-vm-n"));
    run.result("n a session that is not the reader: no frame, no prompt", stranger.refusal.as_deref().is_some_and(|said| said.contains("was not handed")) && stranger.took < fast, &stranger.said());

    // c: the lock ends the reading; the unlock gives it back, unasked.
    if allowed {
        run.want("lock", true);
        let locked = read(&reader);
        run.want("unlock", true);
        let unlocked = read(&reader);
        run.result(
            "c locked: refused, no prompt; unlocked: frames again, no prompt",
            locked.refusal.as_deref().is_some_and(|said| said.contains("locked")) && locked.took < fast && unlocked.refusal.is_none() && unlocked.took < fast,
            &format!("locked {}; unlocked {}", locked.said(), unlocked.said()),
        );
    }
    epilot::end_screen_memory_reader(m);

    run.line("END");
    assert!(!run.failed.load(Ordering::SeqCst), "a case failed: see RESULT lines");
}
