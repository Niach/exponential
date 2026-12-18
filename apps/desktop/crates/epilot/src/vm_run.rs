//! #EXP-2804: the real run of a space run on both targets, in the eDE VM
//! (never a person's live session). Ignored; run inside the VM as the
//! seated person (`systemd-run --user`), with `E2804_DIR` a directory the
//! host reads: the run writes `WANT <n> <action>` lines to `$E2804_DIR/steps`
//! and the host answers at the VM's own keyboard (`VBoxManage controlvm
//! keyboardputscancode`: Ctrl+Alt+Delete, Tab, Enter / Escape), then
//! touches `$E2804_DIR/done-<n>`. Each case's outcome is a `RESULT` line.
//! Danny's rule (once per app, for its lifetime): nothing here is ever
//! asked; the compositor answers each registration at once, and the
//! person's ways back are Esc, the tray's Stop and the lock.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::backend::Target;
use crate::host::Hosts;
use crate::screen_run::{self, Answer};
use crate::server::ToolHost;

struct Run {
    dir: PathBuf,
    step: std::sync::atomic::AtomicU32,
    failed: std::sync::atomic::AtomicBool,
}

impl Run {
    fn line(&self, text: &str) {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("steps")).unwrap();
        writeln!(file, "{text}").unwrap();
        eprintln!("{text}");
    }

    /// Ask the host for `action` at the VM's keyboard; `wait` = until it
    /// says it is done (else the call that raises the prompt waits).
    fn want(&self, action: &str, wait: bool) -> u32 {
        let n = self.step.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let _ = std::fs::remove_file(self.dir.join(format!("done-{n}")));
        self.line(&format!("WANT {n} {action}"));
        if wait {
            self.done(n);
        }
        n
    }

    fn done(&self, n: u32) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !self.dir.join(format!("done-{n}")).exists() {
            assert!(Instant::now() < deadline, "the host never did step {n}");
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn result(&self, case: &str, ok: bool, said: &str) {
        if !ok {
            self.failed.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.line(&format!("RESULT {} | {case} | {}", if ok { "PASS" } else { "FAIL" }, said.replace('\n', " ")));
    }
}

fn text(reply: &Value) -> String {
    reply["content"][0]["text"].as_str().unwrap_or_default().to_string()
}

fn ok(reply: &Value) -> bool {
    reply["isError"] != true
}

/// The call, timed.
fn timed(hosts: &Hosts, session: &str, name: &str, args: Value) -> (Value, Duration) {
    let at = Instant::now();
    let reply = hosts.call(session, "VM check", name, args);
    (reply, at.elapsed())
}

fn person() -> Value {
    json!({ "screen": "person" })
}

fn space() -> Value {
    json!({ "screen": "space" })
}

/// A space run, its turn started; `from_person` = its turns start on the
/// person's screen (a display pick).
fn space_run(hosts: &Hosts, session: &str, from_person: bool) -> Target {
    crate::set_run_root(session, session);
    crate::backend::admit_space(session, false);
    let space = hosts.admit_space(session, from_person);
    hosts.turn_started(session);
    space
}

fn next_turn(hosts: &Hosts, session: &str) {
    hosts.turn_ended(session);
    hosts.turn_started(session);
}

/// The run's own capture of the person's screen, as a tool call makes it
/// (`backend::open(Person, Some(run))`: the run's grant), and screen
/// memory's (`None`: the process grant).
fn person_shot(run: Option<&str>) -> Result<(), String> {
    let backend = crate::backend::open(Target::Person, run)?;
    let display = backend.displays()?.into_iter().next().ok_or("no display")?;
    backend.screenshot(&display).map(|_| ())
}

#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_a_space_run_on_both_targets() {
    let dir = PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR"));
    let run = Arc::new(Run { dir, step: Default::default(), failed: Default::default() });
    let hosts = Arc::new(Hosts::default());
    let fast = Duration::from_secs(2);

    // 9: Agent space only: refused at once, by the app and by the compositor.
    let k = "e2804-vm-k";
    let space_k = space_run(&hosts, k, false);
    crate::set_work_display(Some(crate::work_screen::SPACE_PICK.to_string()));
    std::thread::sleep(Duration::from_secs(1));
    let (reply, took) = timed(&hosts, k, "use_screen", person());
    let direct = crate::backend::confirm_screen_run(k, &screen_run::run_id(), Some(k), screen_run::Permission::ComputerUse, false);
    crate::set_work_display(None);
    std::thread::sleep(Duration::from_secs(1));
    run.result("9 Agent space only: refused at once, the compositor refuses too, still in its space", text(&reply) == screen_run::SPACE_ONLY && took < fast && direct == Answer::SpaceOnly && hosts.home_of(k) == Some(space_k), &format!("{} after {took:?}; compositor {direct:?}", text(&reply)));
    ToolHost::end(&*hosts, k);

    // 1, 5: a space run moves to the person's screen and back, never asked.
    let a = "e2804-vm-a";
    let space_a = space_run(&hosts, a, false);
    let (shot, _) = timed(&hosts, a, "screenshot", json!({}));
    run.result("1a the space run sees its space", ok(&shot), &format!("{space_a:?}: {}", if ok(&shot) { "screenshot ok".into() } else { text(&shot) }));
    let (reply, took) = timed(&hosts, a, "use_screen", person());
    run.want("shot no-prompt", true);
    run.result("1b use_screen person: no prompt, at once", text(&reply) == screen_run::ON_PERSON && took < fast, &format!("{} after {took:?}", text(&reply)));
    let (shot, _) = timed(&hosts, a, "screenshot", json!({}));
    let (moved, _) = timed(&hosts, a, "mouse_move", json!({ "x": 40, "y": 40 }));
    let (windows, _) = timed(&hosts, a, "list_windows", json!({}));
    run.result("1c the person's screen: capture, input, windows through the run's grant", ok(&shot) && ok(&moved) && ok(&windows), &format!("screenshot {} / mouse_move {} / list_windows {}", ok(&shot), text(&moved), ok(&windows)));
    let (back, _) = timed(&hosts, a, "use_screen", space());
    let (shot, _) = timed(&hosts, a, "screenshot", json!({}));
    let (again, took) = timed(&hosts, a, "use_screen", person());
    run.result("5b use_screen space and person again: at once", text(&back) == screen_run::IN_SPACE && ok(&shot) && text(&again) == screen_run::ON_PERSON && took < fast, &format!("{} / space screenshot {} / {} after {took:?}", text(&back), ok(&shot), text(&again)));
    next_turn(&hosts, a);
    run.result("5c the next turn starts in its space (its preference)", hosts.current_of(a) == Some(space_a), &format!("{:?}", hosts.current_of(a)));
    ToolHost::end(&*hosts, a);

    // P: a run whose turns start on the person's screen (a display pick).
    let p = "e2804-vm-p";
    let space_p = space_run(&hosts, p, true);
    let (shot, took) = timed(&hosts, p, "screenshot", json!({}));
    let (moved, _) = timed(&hosts, p, "mouse_move", json!({ "x": 50, "y": 50 }));
    run.result("P1 it starts on the person's screen, no prompt", ok(&shot) && ok(&moved) && took < fast && hosts.current_of(p) == Some(Target::Person), &format!("screenshot {} after {took:?} / mouse_move {}", ok(&shot), text(&moved)));
    let (back, _) = timed(&hosts, p, "use_screen", space());
    let (launched, _) = timed(&hosts, p, "screenshot", json!({}));
    run.result("P2 it moves to its own space", text(&back) == screen_run::IN_SPACE && ok(&launched) && hosts.current_of(p) == Some(space_p), &format!("{} / space screenshot {}", text(&back), ok(&launched)));
    next_turn(&hosts, p);
    run.result("P3 the next turn starts on the person's screen again", hosts.current_of(p) == Some(Target::Person), &format!("{:?}", hosts.current_of(p)));
    ToolHost::end(&*hosts, p);

    // 4, 10: Esc during a call takes the screen back.
    let c = "e2804-vm-c";
    let space_c = space_run(&hosts, c, false);
    let (reply, _) = timed(&hosts, c, "use_screen", person());
    let allowed = text(&reply) == screen_run::ON_PERSON;
    let before = person_shot(Some(c));
    let typing = {
        let hosts = hosts.clone();
        std::thread::spawn(move || hosts.call(c, "VM check", "type", json!({ "text": "e2804 ".repeat(200) })))
    };
    std::thread::sleep(Duration::from_millis(1500));
    run.want("escape", true);
    let typed = typing.join().unwrap();
    let (after, _) = timed(&hosts, c, "use_screen", person());
    run.result("4a Esc while the run types: aborted, back in its space, closed for the turn", allowed && !ok(&typed) && text(&after) == screen_run::TAKEN_BACK && hosts.home_of(c) == Some(space_c), &format!("typing: {}; then {}", text(&typed), text(&after)));
    let own = person_shot(Some(c));
    let memory = person_shot(None);
    run.result("10 taken back, the run's own capture is refused; screen memory's still captures", before.is_ok() && own.is_err() && memory.is_ok(), &format!("before {before:?}; run {own:?}; memory {memory:?}"));
    next_turn(&hosts, c);
    let (reply, took) = timed(&hosts, c, "use_screen", person());
    run.result("4b the next turn: the compositor still refuses the session (its tree)", text(&reply) == screen_run::TAKEN_BACK && took < fast, &format!("{} after {took:?}", text(&reply)));
    std::thread::sleep(Duration::from_secs(31));
    next_turn(&hosts, c);
    let (reply, took) = timed(&hosts, c, "use_screen", person());
    run.result("4c 31 s later still taken back: no timer gives it back", text(&reply) == screen_run::TAKEN_BACK && took < fast, &format!("{} after {took:?}", text(&reply)));
    ToolHost::end(&*hosts, c);

    // D: the tray's Stop (park_session, as the shell sends it).
    let d = "e2804-vm-d";
    space_run(&hosts, d, false);
    let (reply, _) = timed(&hosts, d, "use_screen", person());
    let allowed = text(&reply) == screen_run::ON_PERSON;
    run.want(&format!("stop {d}"), true);
    let (moved, _) = timed(&hosts, d, "mouse_move", json!({ "x": 80, "y": 80 }));
    let (after, _) = timed(&hosts, d, "use_screen", person());
    let closed = |reply: &Value| [screen_run::TAKEN_BACK, screen_run::WITHDRAWN].contains(&text(reply).as_str());
    run.result("4d the tray's Stop: the next call refused, closed for the turn", allowed && !ok(&moved) && closed(&after), &format!("{} / {}", text(&moved), text(&after)));
    run.want(&format!("unstop {d}"), true);
    ToolHost::end(&*hosts, d);

    // 8: computer use off ends every registration.
    let i = "e2804-vm-i";
    space_run(&hosts, i, false);
    let (reply, _) = timed(&hosts, i, "use_screen", person());
    let allowed = text(&reply) == screen_run::ON_PERSON;
    hosts.shutdown();
    let own = person_shot(Some(i));
    run.result("8 computer use off: the run's grant on the person's screen is gone", allowed && own.is_err(), &format!("run capture {own:?}"));

    // 7: the lock ends the registration (the desktop's own end: no retry).
    // Last: the VM's lock is typed open with a password the VM's keyboard
    // layout may garble. A fresh hub (the switch-off above ended the last).
    let hosts = Arc::new(Hosts::default());
    let e = "e2804-vm-e";
    let space_e = space_run(&hosts, e, false);
    let (reply, _) = timed(&hosts, e, "use_screen", person());
    let allowed = text(&reply) == screen_run::ON_PERSON;
    run.want("lock", true);
    let (moved, _) = timed(&hosts, e, "mouse_move", json!({ "x": 90, "y": 90 }));
    let (after, took) = timed(&hosts, e, "use_screen", person());
    run.result("7 the lock: the next call reads withdrawn, back in its space, no retry in the turn", allowed && text(&moved) == screen_run::WITHDRAWN && text(&after) == screen_run::WITHDRAWN && took < fast && hosts.home_of(e) == Some(space_e), &format!("{} / {}", text(&moved), text(&after)));
    ToolHost::end(&*hosts, e);
    run.want("unlock", true);

    run.line("END");
    assert!(!run.failed.load(std::sync::atomic::Ordering::SeqCst), "a case failed: see RESULT lines");
}

/// #EXP-2818, the real run in the eDE VM: the stored screen opens by the
/// app's permission (`screenMemoryRead`) and never by a question
/// ([`Hosts::memory_gate`], [`Hosts::capture_verdict`]) on the real desktop.
/// The frames themselves: `epilot-screen`'s `vm_screen_memory_frames`. Same
/// rig as [`vm_a_space_run_on_both_targets`] (`E2804_DIR`). `PROMPTS 0`: no
/// row raises a prompt, whatever the person has allowed.
///
/// `E2818_PERMISSION` = what the VM's desktop holds for this app when the
/// run starts: unset or `off` (never allowed: the state of a desktop whose
/// grants store is not in yet), `on`, `withdrawn`. With `on` the run asks
/// the host for the lock and for the tray's Stop, each undone after its row.
#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_screen_memory_permission() {
    use screen_run::Verdict;
    let dir = PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR"));
    let run = Arc::new(Run { dir, step: Default::default(), failed: Default::default() });
    let hosts = Arc::new(Hosts::default());
    let fast = Duration::from_secs(2);
    let state = std::env::var("E2818_PERMISSION").unwrap_or_else(|_| "off".to_string());
    run.line("PROMPTS 0");
    let gate = |session: &str| {
        let started = Instant::now();
        let refused = hosts.memory_gate(session).map(|reply| text(&reply));
        (refused, started.elapsed())
    };
    let (reader, root) = ("e2818-vm-reader", "e2818-vm-root");
    hosts.set_remembers(reader, Some(root));

    // p1: a session that is not the reader, whatever the desktop holds.
    let (refused, took) = gate("e2818-vm-stranger");
    run.result("p1 a session that was not handed screen memory: refused, the desktop not asked", refused.as_deref() == Some(screen_run::MEMORY_NOT_READER) && took < fast, &format!("{refused:?} after {took:?}"));

    // p2: the reader and the capturer, by what the desktop holds.
    let (refused, took) = gate(reader);
    let capture = hosts.capture_verdict();
    let (want_read, want_capture) = match state.as_str() {
        "on" => (None, Some(Verdict::Allowed)),
        "withdrawn" => (Some(screen_run::memory_refusal(Verdict::Withdrawn)), Some(Verdict::Withdrawn)),
        _ => (Some(screen_run::memory_refusal(Verdict::NotAllowed)), Some(Verdict::NotAllowed)),
    };
    run.result(&format!("p2 permission {state}: the reader's read and the capture get the desktop's verdict, no prompt"), refused.as_deref() == want_read && capture == want_capture && took < fast, &format!("read {refused:?} after {took:?}, capture {capture:?}"));

    // p3: only the app's own root connection asks.
    let space = "e2818-vm-space";
    space_run(&hosts, space, false);
    let _ = timed(&hosts, space, "screenshot", json!({}));
    let from_space = crate::backend::vm_holds_refused(Some(space), reader, root);
    let anonymous = crate::backend::vm_holds_refused(None, reader, root);
    run.result("p3 the check from a space grant and from an anonymous connection: Forbidden", from_space == "Forbidden" && anonymous == "Forbidden", &format!("space {from_space}, anonymous {anonymous}"));
    hosts.end(space);

    // p4: a session the desktop pinned to one root names another: refused.
    hosts.set_remembers("e2818-vm-moved", Some(root));
    let first = gate("e2818-vm-moved").0;
    hosts.set_remembers("e2818-vm-moved", None);
    hosts.set_remembers("e2818-vm-moved", Some("e2818-vm-other-root"));
    let (moved, took) = gate("e2818-vm-moved");
    run.result("p4 a session checked under one root, then under another: refused by the desktop", moved.is_some() && (state != "on" || (first.is_none() && moved.as_deref().is_some_and(|said| said.contains("another conversation")))) && took < fast, &format!("first {first:?}, then {moved:?}"));
    hosts.set_remembers("e2818-vm-moved", None);

    // p5: Agent space only refuses here, before the desktop is asked.
    crate::set_work_display(Some(crate::work_screen::SPACE_PICK.to_string()));
    let (refused, _) = gate(reader);
    let capture = hosts.capture_verdict();
    crate::set_work_display(None);
    run.result("p5 Agent space only: no read, nothing kept", refused.as_deref() == Some(screen_run::MEMORY_SPACE_ONLY) && capture == Some(Verdict::SpaceOnly), &format!("read {refused:?}, capture {capture:?}"));

    if state == "on" {
        // p6: the lock ends the reading and the keeping; the unlock gives both back.
        run.want("lock", true);
        let (refused, took) = gate(reader);
        let capture = hosts.capture_verdict();
        run.result("p6 the screen locked: no read, nothing new kept, no prompt", refused.as_deref() == Some(screen_run::memory_refusal(Verdict::Locked)) && capture == Some(Verdict::Locked) && took < fast, &format!("read {refused:?}, capture {capture:?}"));
        run.want("unlock", true);
        let (refused, _) = gate(reader);
        run.result("p7 unlocked: read again, not asked", refused.is_none() && hosts.capture_verdict() == Some(Verdict::Allowed), &format!("{refused:?}"));

        // p8: the tray's Stop for the reader's tree stops a session the
        // tree starts afterwards (its call) and the capture.
        run.want(&format!("take-back {root}"), true);
        let (refused, _) = gate(reader);
        let call = "e2818-vm-call";
        hosts.set_remembers(call, Some(root));
        hosts.set_call_reader(call);
        screen_run::call_here(call, true);
        let (child, _) = gate(call);
        screen_run::call_here(call, false);
        let capture = hosts.capture_verdict();
        let stopped = Some(screen_run::memory_refusal(Verdict::TakenBack));
        run.result("p8 the tree stopped in the tray: the reader, a call it starts afterwards and the capture all stop", refused.as_deref() == stopped && child.as_deref() == stopped && capture == Some(Verdict::TakenBack), &format!("reader {refused:?}, call {child:?}, capture {capture:?}"));
        hosts.set_remembers(call, None);
        run.want(&format!("give-back {root}"), true);
        let (refused, _) = gate(reader);
        run.result("p9 allowed again by the person: read again", refused.is_none(), &format!("{refused:?}"));
    }
    hosts.set_remembers(reader, None);
    assert!(!run.failed.load(std::sync::atomic::Ordering::SeqCst), "a row failed: see the RESULT lines");
}

/// #EXP-2818 (Voice listening), the real run in the eDE VM, at the HOST
/// (the compositor's own row is [`vm_voice_listening`], #459): the end of
/// listening, said to the real desktop, closes a spoken turn that ANOTHER
/// party than the hearer hosts. This process plays the host (the row's mark
/// alone makes the turn spoken, as in the background service) and the
/// closing events are said on connections of their own. Same rig as
/// [`vm_a_space_run_on_both_targets`] (`E2804_DIR`); `PROMPTS 0`.
///
/// `E2818_VOICE=on` = the VM's desktop holds `voiceScreenRead` AND computer
/// use for this app (else the rows that need the screen open are skipped
/// and said so). This binary is not the signed app: its "listening" must be
/// refused, which row l4 checks; the signed app's own Mute is the tray's
/// (`E2818_APP_MUTE=1`: the host mutes and unmutes the running app when
/// asked, rows l7 and l8).
#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_voice_listening_host() {
    use screen_run::Opener;
    let dir = PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR"));
    let run = Arc::new(Run { dir, step: Default::default(), failed: Default::default() });
    let hosts = Arc::new(Hosts::default());
    let fast = Duration::from_secs(2);
    let on = std::env::var("E2818_VOICE").is_ok_and(|state| state == "on");
    run.line("PROMPTS 0");
    let (s, root) = ("e2818-vm-ear", "e2818-vm-ear-root");
    hosts.admit(s, Target::Person);
    screen_run::set_root(s, root);
    let spoken_turn = |row: &str| {
        hosts.turn_ended(s);
        crate::prompt_row(s, row, Some("voice"), true);
        hosts.turn_started(s);
        hosts.turn_prompt_of(s, Opener::Own, Some(row));
    };
    let call = |tool: &str| {
        let started = Instant::now();
        let refused = hosts.person_gate(s, tool).map(|reply| text(&reply));
        (refused, started.elapsed())
    };
    if !on {
        spoken_turn("l0");
        let (refused, took) = call("screenshot");
        run.result("l0 the voice permission is not held: a spoken turn reads its refusal, never the listening text", refused.as_deref().is_some_and(|said| said != screen_run::VOICE_OVER) && took < fast, &format!("{refused:?}"));
        hosts.turn_ended(s);
        run.line("SKIPPED l1-l8: E2818_VOICE is not on");
        assert!(!run.failed.load(std::sync::atomic::Ordering::SeqCst), "a row failed: see the RESULT lines");
        return;
    }

    // l1: listening: the spoken turn sees, and acts under Computer use.
    spoken_turn("l1");
    let (sees, _) = call("screenshot");
    let (acts, _) = call("left_click");
    let shot = person_shot(Some(s));
    run.result("l1 listening: a spoken turn hosted here sees and acts", sees.is_none() && acts.is_none() && shot.is_ok(), &format!("sees {sees:?}, acts {acts:?}, capture {shot:?}"));

    // l2: "not listening" said on another connection while the turn holds
    // its Computer use registration: the desktop ends it, the next call is
    // refused with the listening text, fast, nothing is registered.
    let said = crate::backend::vm_voice_listening(None, false);
    let shot = person_shot(Some(s));
    let (refused, took) = call("left_click");
    let (seeing, _) = call("screenshot");
    run.result("l2 not listening: the registration is ended at the desktop and every call reads the listening text", said.starts_with("ok ") && shot.is_err() && refused.as_deref() == Some(screen_run::VOICE_OVER) && seeing.as_deref() == Some(screen_run::VOICE_OVER) && took < fast, &format!("said {said}; capture {shot:?}; act {refused:?} after {took:?}; see {seeing:?}"));

    // l3: the generation moved though nobody is left not listening (the
    // sender is no declared hearing app): the SAME turn stays closed.
    let (again, _) = call("screenshot");
    run.result("l3 the same turn stays closed afterwards", again.as_deref() == Some(screen_run::VOICE_OVER), &format!("{again:?}"));

    // l4: "listening" from a peer that is not the signed app, and anything
    // from an agent space: refused.
    let unsigned = crate::backend::vm_voice_listening(None, true);
    let space = "e2818-vm-ear-space";
    space_run(&hosts, space, false);
    let _ = timed(&hosts, space, "screenshot", json!({}));
    let (space_false, space_true) = (crate::backend::vm_voice_listening(Some(space), false), crate::backend::vm_voice_listening(Some(space), true));
    hosts.end(space);
    run.result("l4 listening from an unsigned peer, and either value from an agent space: refused", !unsigned.starts_with("ok ") && !space_false.starts_with("ok ") && !space_true.starts_with("ok "), &format!("unsigned true: {unsigned}; space false: {space_false}; space true: {space_true}"));

    // l5: the NEXT turn is its own.
    spoken_turn("l5");
    let (sees, _) = call("screenshot");
    run.result("l5 the next spoken turn sees again", sees.is_none(), &format!("{sees:?}"));

    // l6: the lock moves the generation: the turn is closed, also after
    // the unlock.
    run.want("lock", true);
    run.want("unlock", true);
    let (refused, _) = call("screenshot");
    run.result("l6 locked and unlocked while it ran: closed for the rest of the turn", refused.as_deref() == Some(screen_run::VOICE_OVER), &format!("{refused:?}"));

    if std::env::var("E2818_APP_MUTE").is_ok() {
        // l7, l8: the signed app's own Mute (its tray), then its unmute.
        spoken_turn("l7");
        let (sees, _) = call("screenshot");
        run.want("app-mute", true);
        let (muted, took) = call("screenshot");
        run.result("l7 Mute in the app's tray closes the spoken turn hosted here", sees.is_none() && muted.as_deref() == Some(screen_run::VOICE_OVER) && took < fast, &format!("before {sees:?}, muted {muted:?}"));
        spoken_turn("l8a");
        let (while_muted, _) = call("screenshot");
        run.want("app-unmute", true);
        let (same_turn, _) = call("screenshot");
        spoken_turn("l8b");
        let (next, _) = call("screenshot");
        run.result("l8 while muted a new spoken turn gets nothing; unmute does not reopen it; the turn after it sees", while_muted.as_deref() == Some(screen_run::VOICE_OVER) && same_turn.as_deref() == Some(screen_run::VOICE_OVER) && next.is_none(), &format!("muted {while_muted:?}, same turn after unmute {same_turn:?}, next {next:?}"));
    } else {
        run.line("SKIPPED l7-l8: E2818_APP_MUTE is not set (the signed app's own Mute)");
    }
    hosts.turn_ended(s);
    hosts.end(s);
    screen_run::voice_forget(s);
    run.line("END");
    assert!(!run.failed.load(std::sync::atomic::Ordering::SeqCst), "a row failed: see the RESULT lines");
}

/// The tray's Stop for `E2804_PARK` (`true`/`false` in `E2804_PARKED`), as
/// the shell sends it (`park_session`); run by a binary root's policy names.
#[test]
#[ignore = "the eDE VM only"]
fn vm_park() {
    let session = std::env::var("E2804_PARK").expect("E2804_PARK");
    let parked = std::env::var("E2804_PARKED").map(|value| value == "true").unwrap_or(true);
    crate::backend::vm_park(&session, parked).unwrap();
}

/// #459, Voice listening at the compositor (the host's spoken turn asks
/// the voice hold first and waits for the grants store): a Computer use
/// run registered for a spoken turn (`spoken`), then a `false` from a
/// process that is no hearing app (none declared: listening before) ends
/// it at once, its held input let go, the generation moved, its next call
/// refused; a process inside an agent space is refused either value.
#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_voice_listening() {
    use ede_protocol::{Capability, CaptureTarget, Client, InputEvent, Permission, RunId, SessionId};
    let dir = PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR"));
    let run = Run { dir: dir.clone(), step: Default::default(), failed: Default::default() };
    let ede = crate::backend::vm_ede().expect("an eDE session");
    let (mut root, socket) = ede.vm_root().expect("the rig's root connection");
    root.set_space_only(false).unwrap();
    let (v, turn) = (SessionId::new("e2804-vm-v").unwrap(), RunId::new("turn-v1").unwrap());
    let before = root.screen_run_holds(&v, &v, Permission::VoiceScreenRead).map(|h| h.listening);
    let said = root.confirm_screen_run_spoken(v.clone(), turn.clone(), v.clone(), Permission::ComputerUse, true);
    let hands = root.mint_for_run(v.clone(), Some(turn.clone()), vec![Capability::InputPerson, Capability::Capture], None);
    let output = root.outputs().ok().and_then(|o| o.first().map(|o| o.name.clone())).unwrap_or_default();
    let mut grant = hands.as_ref().ok().and_then(|g| ede.vm_with(g.token.clone()).ok());
    let held = grant.as_mut().map(|g| g.hold_input().is_ok() && g.input(InputEvent::Key { key: 30, pressed: true }).is_ok() && g.capture(CaptureTarget::Output { name: output.clone() }).is_ok());
    run.result("V1 a spoken Computer use run registers (no hearing app declared: listening) and holds input", said.as_ref().is_ok_and(|a| a.allowed) && held == Some(true) && matches!(before, Ok(Some(_))), &format!("{said:?} / held {held:?} / listening before {before:?}"));

    let at = Instant::now();
    let off = Client::anonymous_at(&socket).and_then(|mut c| c.voice_listening(false));
    let took = at.elapsed();
    let next = grant.as_mut().map(|g| g.input(InputEvent::Key { key: 30, pressed: false }).is_err() && g.capture(CaptureTarget::Output { name: output.clone() }).is_err());
    let reconnect = hands.as_ref().ok().map(|g| ede.vm_with(g.token.clone()).is_err());
    let moved = match (&before, &off) {
        (Ok(Some(was)), Ok(now)) => now > was,
        _ => false,
    };
    run.want("shot voice-off", true);
    run.result("V2 voice_listening false from a process that is no app: the spoken run ends at once, input let go, the generation moved, its next call refused", off.is_ok() && moved && next == Some(true) && reconnect == Some(true) && took < Duration::from_secs(2), &format!("{off:?} after {took:?} (before {before:?}) / next call refused {next:?} / grant gone {reconnect:?}"));
    let after = root.screen_run_holds(&v, &v, Permission::VoiceScreenRead).map(|h| h.listening);
    run.result("V3 no hearing app declared: listening again at the new generation (a later turn starts afresh)", matches!((&after, &off), (Ok(Some(g)), Ok(o)) if g == o), &format!("{after:?}"));

    // V4: a process inside an agent space, over its own anonymous hello.
    let hosts = Arc::new(Hosts::default());
    let s = "e2804-vm-vs";
    space_run(&hosts, s, false);
    let out = dir.join("voice-from-space");
    let _ = std::fs::remove_file(&out);
    let exe = std::env::current_exe().unwrap();
    let script = format!("E2804_SAY='{}' E2804_SOCKET='{}' '{}' --exact vm_run::vm_voice_listening_sender --ignored --nocapture", out.display(), socket.display(), exe.display());
    let launched = hosts.call(s, "VM check", "launch_app", json!({ "argv": ["sh", "-c", script] }));
    let deadline = Instant::now() + Duration::from_secs(60);
    while !out.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    let heard = std::fs::read_to_string(&out).unwrap_or_default();
    let still = root.screen_run_holds(&v, &v, Permission::VoiceScreenRead).map(|h| h.listening);
    run.result("V4 a process inside an agent space: false and true refused, nothing moved", heard.lines().count() == 2 && heard.lines().all(|l| l.starts_with("err")) && matches!((&still, &after), (Ok(a), Ok(b)) if a == b), &format!("launch {} / said {heard:?} / listening {still:?}", text(&launched)));
    ToolHost::end(&*hosts, s);
    run.line("END");
    assert!(!run.failed.load(std::sync::atomic::Ordering::SeqCst), "a case failed");
}

/// [`vm_voice_listening`]'s sender inside the agent space: says `false`
/// then `true` on an anonymous hello and writes what came back.
#[test]
#[ignore = "the eDE VM only: launched into a space by vm_voice_listening"]
fn vm_voice_listening_sender() {
    let (Ok(out), Ok(socket)) = (std::env::var("E2804_SAY"), std::env::var("E2804_SOCKET")) else { return };
    let say = |listening: bool| match ede_protocol::Client::anonymous_at(std::path::Path::new(&socket)).and_then(|mut c| c.voice_listening(listening)) {
        Ok(generation) => format!("ok {generation}"),
        Err(err) => format!("err {err}"),
    };
    let said = format!("{}\n{}\n", say(false), say(true));
    std::fs::write(format!("{out}.tmp"), said).unwrap();
    std::fs::rename(format!("{out}.tmp"), out).unwrap();
}
