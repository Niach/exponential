//! #EXP-2804: the real run of a space run on both targets, in the eDE VM
//! (never a person's live session). Ignored; run inside the VM as the
//! seated person (`systemd-run --user`), with `E2804_DIR` a directory the
//! host reads: the run writes `WANT <n> <action>` lines to `$E2804_DIR/steps`
//! and the host answers at the VM's own keyboard (`VBoxManage controlvm
//! keyboardputscancode`: Ctrl+Alt+Delete, Tab, Enter / Escape), then
//! touches `$E2804_DIR/done-<n>`. Each case's outcome is a `RESULT` line.
//! The yes and the no are the person's at the sealed prompt; nothing here
//! answers it.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::backend::Target;
use crate::host::Hosts;
use crate::screen_run::{self, Answer, Opener};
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

/// A space run of the person's own account, its turn opened by their message.
fn own_space_run(hosts: &Hosts, session: &str) -> Target {
    crate::backend::admit_space(session, false);
    let space = hosts.admit_space(session);
    crate::set_run_origin(session, "from your account (VM check)", true);
    hosts.turn_prompt(session, Opener::Own);
    hosts.turn_started(session);
    space
}

/// The next turn of the chat, opened by `opener`, the person's keyboard
/// used just before (`presence`).
fn next_turn(run: &Run, hosts: &Hosts, session: &str, opener: Opener, presence: bool) {
    hosts.turn_ended(session);
    if presence {
        run.want("presence", true);
    }
    hosts.turn_prompt(session, opener);
    hosts.turn_started(session);
}

/// Pauses between questions (the host's gap, the seat's after a no).
fn rest() {
    std::thread::sleep(Duration::from_secs(7));
}

/// The run's own capture of the person's screen, as a tool call makes it
/// (`backend::open(Person, Some(run))`: the run's grant), and screen
/// memory's (`None`: the process grant).
fn person_shot(run: Option<&str>) -> Result<(), String> {
    let backend = crate::backend::open(Target::Person, run)?;
    let display = backend.displays()?.into_iter().next().ok_or("no display")?;
    backend.screenshot(&display).map(|_| ())
}

/// A question straight to the desktop continuing `parked` (what an own
/// turn sends): the desktop asks again unless it still holds that yes.
fn continue_at_desktop(run: &Run, session: &str, parked: Option<&str>) -> (Answer, Duration) {
    run.want("deny", false);
    let at = Instant::now();
    let answer = crate::backend::confirm_screen_run(session, &screen_run::run_id(), "VM check · continuing the parked yes", parked, false, &|| false);
    (answer, at.elapsed())
}

#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_a_space_run_on_both_targets() {
    let dir = PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR"));
    let run = Arc::new(Run { dir, step: Default::default(), failed: Default::default() });
    let hosts = Arc::new(Hosts::default());
    let fast = Duration::from_secs(2);

    // 9: Agent space only refuses before anything is asked.
    let k = "e2804-vm-k";
    let space_k = own_space_run(&hosts, k);
    crate::set_work_display(Some(crate::work_screen::SPACE_PICK.to_string()));
    let (reply, took) = timed(&hosts, k, "use_screen", person());
    crate::set_work_display(None);
    run.result("9 Agent space only: refused, nothing asked, still in its space", text(&reply) == screen_run::SPACE_ONLY && took < fast && hosts.home_of(k) == Some(space_k), &format!("{} after {took:?}", text(&reply)));
    ToolHost::end(&*hosts, k);

    // 1, 2, 5: both targets in one run, the yes, back and forth, the carry-over.
    let a = "e2804-vm-a";
    let space = own_space_run(&hosts, a);
    let (shot, _) = timed(&hosts, a, "screenshot", json!({}));
    run.result("1a the space run sees its space", ok(&shot), &format!("{space:?}: {}", if ok(&shot) { "screenshot ok".into() } else { text(&shot) }));
    run.want("allow", false);
    let (reply, took) = timed(&hosts, a, "use_screen", person());
    run.result("1b first use_screen person: the sealed prompt (label, opener, origin), Allow", text(&reply) == screen_run::ON_PERSON && took > fast, &format!("{} after {took:?}", text(&reply)));
    let (shot, _) = timed(&hosts, a, "screenshot", json!({}));
    let (moved, _) = timed(&hosts, a, "mouse_move", json!({ "x": 40, "y": 40 }));
    let (windows, _) = timed(&hosts, a, "list_windows", json!({}));
    run.result("1c the person's screen: capture, input, windows through the run's grant", ok(&shot) && ok(&moved) && ok(&windows), &format!("screenshot {} / mouse_move {} / list_windows {}", ok(&shot), text(&moved), ok(&windows)));
    let (back, _) = timed(&hosts, a, "use_screen", json!({ "screen": "space" }));
    let (shot, _) = timed(&hosts, a, "screenshot", json!({}));
    let (again, took) = timed(&hosts, a, "use_screen", person());
    run.result("5b use_screen space and person again: no second prompt", text(&back) == screen_run::IN_SPACE && ok(&shot) && text(&again) == screen_run::ON_PERSON && took < fast, &format!("{} / space screenshot {} / {} after {took:?}", text(&back), ok(&shot), text(&again)));

    rest();
    next_turn(&run, &hosts, a, Opener::Own, true);
    let (reply, took) = timed(&hosts, a, "use_screen", person());
    let (moved, _) = timed(&hosts, a, "mouse_move", json!({ "x": 60, "y": 60 }));
    run.result("2a the person's own next message, input within 60 s: no prompt, calls work", text(&reply) == screen_run::ON_PERSON && took < fast && ok(&moved), &format!("{} after {took:?}; mouse_move {}", text(&reply), text(&moved)));

    // 3: a teammate's message right after a yes.
    rest();
    hosts.turn_ended(a);
    let parked = hosts.parked_of(a);
    run.want("presence", true);
    hosts.turn_prompt(a, Opener::Member);
    hosts.turn_started(a);
    run.want("allow", false);
    let (reply, took) = timed(&hosts, a, "use_screen", person());
    run.result("3a a teammate's message opened the turn: prompt naming it", parked.is_some() && text(&reply) == screen_run::ON_PERSON && took > fast, &format!("parked {}; {} after {took:?}", parked.is_some(), text(&reply)));
    ToolHost::end(&*hosts, a);
    rest();
    let (answer, took) = continue_at_desktop(&run, a, parked.as_deref());
    run.result("3b the parked yes is gone at the desktop: continuing it asks", answer == Answer::Declined && took > fast, &format!("{answer:?} after {took:?}"));

    // 3: a wake (a child's report, CI) right after a yes.
    rest();
    let f = "e2804-vm-f";
    own_space_run(&hosts, f);
    run.want("allow", false);
    let (reply, _) = timed(&hosts, f, "use_screen", person());
    let allowed = text(&reply) == screen_run::ON_PERSON;
    rest();
    hosts.turn_ended(f);
    let parked = hosts.parked_of(f);
    run.want("presence", true);
    hosts.turn_prompt(f, Opener::Other);
    hosts.turn_started(f);
    run.want("deny", false);
    let (reply, took) = timed(&hosts, f, "use_screen", person());
    run.result("3c a child's report opened the turn: prompt naming it", allowed && parked.is_some() && text(&reply) == screen_run::DECLINED && took > fast, &format!("first yes {allowed}; parked {}; {} after {took:?}", parked.is_some(), text(&reply)));
    ToolHost::end(&*hosts, f);
    std::thread::sleep(Duration::from_secs(12));
    let (answer, took) = continue_at_desktop(&run, f, parked.as_deref());
    run.result("3d the parked yes is gone at the desktop: continuing it asks", answer == Answer::Declined && took > fast, &format!("{answer:?} after {took:?}"));

    // 5: the No holds for the turn; the run stays in its space.
    std::thread::sleep(Duration::from_secs(12));
    let b = "e2804-vm-b";
    let space_b = own_space_run(&hosts, b);
    run.want("deny", false);
    let (reply, took) = timed(&hosts, b, "use_screen", person());
    let (again, took2) = timed(&hosts, b, "use_screen", person());
    let (shot, _) = timed(&hosts, b, "screenshot", json!({}));
    run.result("5a Don't allow: refused, not asked again in the turn, still in its space", text(&reply) == screen_run::DECLINED && took > fast && text(&again) == screen_run::DECLINED && took2 < fast && ok(&shot) && hosts.home_of(b) == Some(space_b), &format!("{} after {took:?}; again {took2:?}; space screenshot {}", text(&reply), ok(&shot)));
    ToolHost::end(&*hosts, b);

    // 4, 10: Esc during a call.
    std::thread::sleep(Duration::from_secs(12));
    let c = "e2804-vm-c";
    let space_c = own_space_run(&hosts, c);
    run.want("allow", false);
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
    run.result("4a Esc while the run types: aborted, the yes ended, back in its space, not asked again", allowed && !ok(&typed) && text(&after) == screen_run::ENDED_THIS_TURN && hosts.home_of(c) == Some(space_c), &format!("typing: {}; then {}", text(&typed), text(&after)));
    let own = person_shot(Some(c));
    let memory = person_shot(None);
    run.result("10 with the yes ended the run's own capture is refused; screen memory's still captures", before.is_ok() && own.is_err() && memory.is_ok(), &format!("before {before:?}; run {own:?}; memory {memory:?}"));
    hosts.turn_ended(c);
    let parked = hosts.parked_of(c);
    run.want("presence", true);
    hosts.turn_prompt(c, Opener::Own);
    hosts.turn_started(c);
    let (reply, took) = timed(&hosts, c, "use_screen", person());
    run.result("4b turn end: nothing parked; the next turn waits (no prompt)", parked.is_none() && text(&reply).contains("too recently") && took < fast, &format!("parked {parked:?}; {}", text(&reply)));
    std::thread::sleep(Duration::from_secs(31));
    run.want("deny", false);
    let (reply, took) = timed(&hosts, c, "use_screen", person());
    run.result("4c after the wait: asked again", text(&reply) == screen_run::DECLINED && took > fast, &format!("{} after {took:?}", text(&reply)));
    ToolHost::end(&*hosts, c);

    // 6: a chat Stop while the prompt is open.
    std::thread::sleep(Duration::from_secs(12));
    let j = "e2804-vm-j";
    own_space_run(&hosts, j);
    let asking = {
        let hosts = hosts.clone();
        std::thread::spawn(move || hosts.call(j, "VM check", "use_screen", person()))
    };
    std::thread::sleep(Duration::from_secs(3));
    run.want("shot prompt-open", true);
    hosts.turn_cancelled(j);
    let reply = asking.join().unwrap();
    run.want("shot prompt-closed", true);
    hosts.turn_ended(j);
    rest();
    hosts.turn_prompt(j, Opener::Own);
    hosts.turn_started(j);
    run.want("deny", false);
    let (again, took) = timed(&hosts, j, "use_screen", person());
    run.result("6 chat Stop with the prompt open: it closes, no wait added (next turn asks)", text(&reply) == crate::host::CANCELLED && text(&again) == screen_run::DECLINED && took > fast, &format!("{}; next turn {} after {took:?}", text(&reply), text(&again)));
    ToolHost::end(&*hosts, j);

    // D: the tray's Stop (park_session, as the shell sends it).
    std::thread::sleep(Duration::from_secs(12));
    let d = "e2804-vm-d";
    own_space_run(&hosts, d);
    run.want("allow", false);
    let (reply, _) = timed(&hosts, d, "use_screen", person());
    let allowed = text(&reply) == screen_run::ON_PERSON;
    run.want(&format!("stop {d}"), true);
    let (moved, _) = timed(&hosts, d, "mouse_move", json!({ "x": 80, "y": 80 }));
    let (after, _) = timed(&hosts, d, "use_screen", person());
    let closed = |reply: &Value| [screen_run::ENDED_THIS_TURN, screen_run::WITHDRAWN].contains(&text(reply).as_str());
    run.result("4d the tray's Stop: the next call refused, the yes ended, not asked again", allowed && !ok(&moved) && closed(&after), &format!("{} / {}", text(&moved), text(&after)));
    run.want(&format!("unstop {d}"), true);
    ToolHost::end(&*hosts, d);

    // 2: a parked yes older than 120 s asks again.
    rest();
    let g = "e2804-vm-g";
    own_space_run(&hosts, g);
    run.want("allow", false);
    let (reply, _) = timed(&hosts, g, "use_screen", person());
    let allowed = text(&reply) == screen_run::ON_PERSON;
    hosts.turn_ended(g);
    std::thread::sleep(Duration::from_secs(115));
    run.want("presence", true);
    std::thread::sleep(Duration::from_secs(6));
    hosts.turn_prompt(g, Opener::Own);
    hosts.turn_started(g);
    run.want("allow-late", false);
    let (reply, took) = timed(&hosts, g, "use_screen", person());
    run.result("2b parked 121 s (input just now): asked again", allowed && text(&reply) == screen_run::ON_PERSON && took > fast, &format!("{} after {took:?}", text(&reply)));
    ToolHost::end(&*hosts, g);

    // 2: no input of the person's for 61 s asks again.
    rest();
    let h = "e2804-vm-h";
    own_space_run(&hosts, h);
    run.want("allow", false);
    let (reply, _) = timed(&hosts, h, "use_screen", person());
    let allowed = text(&reply) == screen_run::ON_PERSON;
    hosts.turn_ended(h);
    std::thread::sleep(Duration::from_secs(65));
    hosts.turn_prompt(h, Opener::Own);
    hosts.turn_started(h);
    run.want("allow-late", false);
    let (reply, took) = timed(&hosts, h, "use_screen", person());
    run.result("2c parked, no input for 65 s: asked again", allowed && text(&reply) == screen_run::ON_PERSON && took > fast, &format!("{} after {took:?}", text(&reply)));
    ToolHost::end(&*hosts, h);

    // 8: computer use off with a yes parked.
    rest();
    let i = "e2804-vm-i";
    own_space_run(&hosts, i);
    run.want("allow", false);
    let (reply, _) = timed(&hosts, i, "use_screen", person());
    let allowed = text(&reply) == screen_run::ON_PERSON;
    run.want("presence", true);
    hosts.turn_ended(i);
    let parked = hosts.parked_of(i);
    hosts.shutdown();
    rest();
    run.want("presence", true);
    let (answer, took) = continue_at_desktop(&run, i, parked.as_deref());
    run.result("8 computer use off with a yes parked: the desktop holds no yes (continuing it asks)", allowed && parked.is_some() && answer == Answer::Declined && took > fast, &format!("parked {}; {answer:?} after {took:?}", parked.is_some()));

    // 7: the lock ends the yes (the desktop's own end: no retry).
    // Last: the VM's lock is typed open with a password the VM's keyboard
    // layout may garble. A fresh hub (the switch-off above ended the last).
    rest();
    let hosts = Arc::new(Hosts::default());
    let e = "e2804-vm-e";
    let space_e = own_space_run(&hosts, e);
    run.want("allow", false);
    let (reply, _) = timed(&hosts, e, "use_screen", person());
    let allowed = text(&reply) == screen_run::ON_PERSON;
    run.want("lock", true);
    let (moved, _) = timed(&hosts, e, "mouse_move", json!({ "x": 90, "y": 90 }));
    let (after, took) = timed(&hosts, e, "use_screen", person());
    run.result("7 the lock: the next call reads withdrawn, back in its space, no re-ask in the turn", allowed && text(&moved) == screen_run::WITHDRAWN && text(&after) == screen_run::WITHDRAWN && took < fast && hosts.home_of(e) == Some(space_e), &format!("{} / {}", text(&moved), text(&after)));
    ToolHost::end(&*hosts, e);
    run.want("unlock", true);


    run.line("END");
    assert!(!run.failed.load(std::sync::atomic::Ordering::SeqCst), "a case failed: see RESULT lines");
}

/// #EXP-2818: `screen_run_holds` on a root connection, timed.
fn holds(session: &str, question: &str) -> (Result<ede_protocol::prompt::screen_run::Answer, String>, Duration) {
    let at = Instant::now();
    let answer = crate::backend::vm_holds(session, question);
    (answer, at.elapsed())
}

/// #EXP-2818: what stands between a run and the stored screen, timed.
fn memory_gate(hosts: &Hosts, session: &str) -> (Option<String>, Duration) {
    let at = Instant::now();
    let refused = hosts.memory_gate(session, "Your Assistant").map(|reply| text(&reply));
    (refused, at.elapsed())
}

fn yes_of(answer: &Result<ede_protocol::prompt::screen_run::Answer, String>) -> (bool, bool) {
    answer.as_ref().map(|answer| (answer.allowed, answer.memory)).unwrap_or((false, false))
}

/// #EXP-2818, the real run in the eDE VM: screen memory's gate
/// ([`Hosts::memory_gate`], [`Hosts::set_remembers`]) on the real desktop
/// confirm, and `screen_run_holds` in every state. The frames themselves:
/// `epilot-screen`'s `vm_screen_memory_frames`. Same rig as
/// [`vm_a_space_run_on_both_targets`] (`E2804_DIR`, the host at the VM's
/// keyboard). `PROMPTS <n>` = how many prompts this run raises.
#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_screen_memory_gate() {
    let dir = PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR"));
    let run = Arc::new(Run { dir, step: Default::default(), failed: Default::default() });
    let hosts = Arc::new(Hosts::default());
    let fast = Duration::from_secs(2);
    run.line("PROMPTS 2");

    // h: no yes at all.
    let (answer, took) = holds("e2818-vm-none", &screen_run::run_id());
    run.result("h1 screen_run_holds, no yes: no, no prompt", yes_of(&answer) == (false, false) && answer.is_ok() && took < fast, &format!("{answer:?} after {took:?}"));

    // f: Agent space only.
    let f = "e2818-vm-f";
    hosts.set_remembers(f, true);
    crate::set_run_origin(f, "from your account (VM check)", true);
    hosts.turn_prompt(f, Opener::Own);
    hosts.turn_started(f);
    crate::set_work_display(Some(crate::work_screen::SPACE_PICK.to_string()));
    let (refused, took) = memory_gate(&hosts, f);
    crate::set_work_display(None);
    run.result("f Work screen = Agent space only: screen memory refused, no prompt", refused.as_deref() == Some(screen_run::MEMORY_SPACE_ONLY) && took < fast, &format!("{refused:?} after {took:?}"));
    hosts.set_remembers(f, false);

    // g: not a reader; a yes for the live screen (the prompt WITHOUT the
    // sentence: the host's picture).
    let g = "e2818-vm-g";
    let space_g = own_space_run(&hosts, g);
    run.want("allow", false);
    let (reply, took) = timed(&hosts, g, "use_screen", person());
    let allowed = text(&reply) == screen_run::ON_PERSON && took > fast;
    let (refused, took) = memory_gate(&hosts, g);
    run.result("g1 a live-screen yes of a run that is not a reader: screen memory refused, no prompt", allowed && refused.as_deref() == Some(screen_run::MEMORY_NOT_ASKED) && took < fast, &format!("live yes {allowed}; {refused:?} after {took:?}"));
    hosts.set_remembers(g, true);
    let (refused, took) = memory_gate(&hosts, g);
    let (again, took2) = timed(&hosts, g, "use_screen", person());
    run.result("g2 it becomes a reader in the same turn: still refused, no prompt, its live yes stands", refused.as_deref() == Some(screen_run::MEMORY_NOT_ASKED) && took < fast && text(&again) == screen_run::ON_PERSON && took2 < fast, &format!("{refused:?} after {took:?}; use_screen {took2:?}"));
    let turn_g = hosts.turn_of(g).unwrap_or_default();
    let (answer, took) = holds(g, &turn_g);
    run.result("h2 screen_run_holds, a yes asked without the sentence: allowed, memory false, no prompt", yes_of(&answer) == (true, false) && took < fast, &format!("{answer:?} after {took:?}"));
    let space = crate::backend::vm_holds_refused(Some(g), g, &turn_g);
    let anonymous = crate::backend::vm_holds_refused(None, g, &turn_g);
    run.result("h3 screen_run_holds from a space grant and from an anonymous connection: Forbidden", space == "Forbidden" && anonymous == "Forbidden", &format!("space grant {space}; anonymous {anonymous}"));

    // A reader asked with the sentence: the yes covers screen memory.
    rest();
    let r = "e2818-vm-r";
    hosts.set_remembers(r, true);
    crate::set_run_origin(r, "from your account (VM check)", true);
    hosts.turn_prompt(r, Opener::Own);
    hosts.turn_started(r);
    run.want("allow", false);
    let (refused, took) = memory_gate(&hosts, r);
    let (again, took2) = memory_gate(&hosts, r);
    run.result("b2 a reader, Allow at the prompt with the sentence: the gate opens, once asked", refused.is_none() && took > fast && again.is_none() && took2 < fast, &format!("{refused:?} after {took:?}; again {again:?} after {took2:?}"));
    let turn_r = hosts.turn_of(r).unwrap_or_default();
    let (answer, took) = holds(r, &turn_r);
    run.result("h4 screen_run_holds, a yes asked with the sentence: allowed, memory true, no prompt", yes_of(&answer) == (true, true) && took < fast, &format!("{answer:?} after {took:?}"));
    hosts.turn_ended(r);
    let parked = hosts.parked_of(r);
    let (answer, took) = holds(r, parked.as_deref().unwrap_or(&turn_r));
    run.result("h5 screen_run_holds, the yes parked: no, no prompt", parked.is_some() && yes_of(&answer) == (false, false) && answer.is_ok() && took < fast, &format!("parked {}; {answer:?} after {took:?}", parked.is_some()));
    ToolHost::end(&*hosts, r);
    hosts.set_remembers(r, false);
    let (answer, took) = holds(r, parked.as_deref().unwrap_or(&turn_r));
    run.result("h6 screen_run_holds, the yes ended: no, no prompt", yes_of(&answer) == (false, false) && answer.is_ok() && took < fast, &format!("{answer:?} after {took:?}"));

    // h: the lock (g's live yes); last, as in the space run's check.
    run.want("lock", true);
    let (answer, took) = holds(g, &turn_g);
    let (refused, took2) = memory_gate(&hosts, g);
    run.result("h7 screen_run_holds, the screen locked: no (locked), no prompt; the gate refuses", yes_of(&answer) == (false, false) && answer.as_ref().is_ok_and(|answer| answer.reason.as_deref() == Some("locked")) && took < fast && refused.is_some() && took2 < fast && hosts.home_of(g) == Some(space_g), &format!("{answer:?} after {took:?}; gate {refused:?} after {took2:?}"));
    ToolHost::end(&*hosts, g);
    run.want("unlock", true);

    run.line("END");
    assert!(!run.failed.load(std::sync::atomic::Ordering::SeqCst), "a case failed: see RESULT lines");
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

/// #EXP-2804 (#338): the prompt's take-back sentence for each run kind, as
/// pictures: a run without an agent space (no tray row: the Assistant, a
/// run placed on a display), a space run before it opened its space and
/// one after. The person says Don't allow.
#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_take_back_sentences() {
    let dir = PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR"));
    let run = Run { dir, step: Default::default(), failed: Default::default() };
    let fast = Duration::from_secs(2);
    run.want("deny", false);
    let at = Instant::now();
    let answer = crate::backend::confirm_screen_run("e2804-vm-desk", &screen_run::run_id(), "VM check · a run on your screen · from your account", None, false, &|| false);
    run.result("T1 a run without an agent space: asked (picture: no Stop, no space line)", answer == Answer::Declined && at.elapsed() > fast, &format!("{answer:?} after {:?}", at.elapsed()));
    rest();
    let hosts = Hosts::default();
    own_space_run(&hosts, "e2804-vm-space");
    run.want("deny", false);
    let (reply, took) = timed(&hosts, "e2804-vm-space", "use_screen", person());
    run.result("T2 a space run that has not opened its space yet (no tray row): asked (picture: no Stop, no space line)", text(&reply) == screen_run::DECLINED && took > fast, &format!("{} after {took:?}", text(&reply)));
    ToolHost::end(&hosts, "e2804-vm-space");
    rest();
    own_space_run(&hosts, "e2804-vm-open");
    let (shot, _) = timed(&hosts, "e2804-vm-open", "screenshot", json!({}));
    run.want("deny", false);
    let (reply, took) = timed(&hosts, "e2804-vm-open", "use_screen", person());
    run.result("T3 a space run with its space open: asked (picture: Stop in the tray, the space line)", ok(&shot) && text(&reply) == screen_run::DECLINED && took > fast, &format!("space screenshot {}; {} after {took:?}", ok(&shot), text(&reply)));
    ToolHost::end(&hosts, "e2804-vm-open");
    run.line("END");
    assert!(!run.failed.load(std::sync::atomic::Ordering::SeqCst), "a case failed: see RESULT lines");
}
