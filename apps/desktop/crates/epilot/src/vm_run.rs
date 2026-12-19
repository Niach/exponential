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
    let answer = crate::backend::confirm_screen_run(session, &screen_run::run_id(), "VM check · continuing the parked yes", parked, false, None, &|| false);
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

/// A reader as the app's is: an agent's conversation (never "from your
/// account"), without a computer grant.
fn reader(hosts: &Hosts, session: &str) {
    hosts.set_remembers(session, true);
    crate::set_run_origin(session, "queued by a team agent (VM check)", false);
}

/// The session's next turn, opened by the person's own message after an
/// utterance of this microphone (`spoken`) or without one.
fn own_turn(hosts: &Hosts, session: &str, spoken: bool) {
    let row = screen_run::run_id();
    if spoken {
        screen_run::voice_said(session, &row);
    }
    hosts.turn_prompt_of(session, Opener::Own, Some(&row));
    hosts.turn_started(session);
}

fn voice_yes(answer: &Result<ede_protocol::prompt::screen_run::Answer, String>) -> (bool, bool, bool) {
    answer.as_ref().map(|answer| (answer.allowed, answer.memory, answer.voice)).unwrap_or((false, false, false))
}

/// #EXP-2818, the real run in the eDE VM: ONE yes for a voice conversation
/// ([`screen_run::VOICES`]), on the real desktop confirm. Same rig as
/// [`vm_a_space_run_on_both_targets`] (`E2804_DIR`, the host at the VM's
/// keyboard; `allow-shot <name>` = a picture of the open prompt, then
/// Allow). Nobody touches the VM's keyboard or pointer between the steps
/// the run asks for: that is the case (someone who only speaks).
/// `E2818_LONG=1` adds the 30 minutes (the VM's idle lock must be off);
/// `E2818_SUSPEND` the rows of a suspend (review T1).
#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_voice_conversation() {
    let dir = PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR"));
    let run = Arc::new(Run { dir, step: Default::default(), failed: Default::default() });
    let hosts = Arc::new(Hosts::default());
    let fast = Duration::from_secs(2);
    let long = std::env::var("E2818_LONG").is_ok_and(|value| value == "1");
    // `E2818_SUSPEND=1`: the host can put the VM to sleep and wake it
    // (`suspend <seconds>`), its screen left unlocked (`[lock] on_suspend`
    // off); `=long` adds the voice yes slept past its 30 minutes.
    let suspend = std::env::var("E2818_SUSPEND").unwrap_or_default();
    run.line(&format!("PROMPTS {}", 9 + if long { 2 } else { 0 } + match suspend.as_str() { "long" => 4, "1" => 2, _ => 0 }));

    // 1: the conversation's first spoken turn asks, in the conversation's words.
    let v = "e2818-vm-voice";
    reader(&hosts, v);
    own_turn(&hosts, v, true);
    run.want("allow-shot voice-prompt", false);
    let (refused, took) = memory_gate(&hosts, v);
    let turn = hosts.turn_of(v).unwrap_or_default();
    let (answer, _) = holds(v, &turn);
    run.result("1 a spoken turn of the reader: the prompt for the voice conversation, Allow; the yes is the conversation's", refused.is_none() && took > fast && voice_yes(&answer) == (true, true, true), &format!("{refused:?} after {took:?}; {answer:?}"));

    // 2: its next spoken turns: no prompt, without any input, past both
    // of a turn's windows (60 s without input, 120 s parked).
    hosts.turn_ended(v);
    std::thread::sleep(Duration::from_secs(65));
    own_turn(&hosts, v, true);
    let (refused, took) = memory_gate(&hosts, v);
    run.result("2a the next spoken turn, 65 s later, no input: no prompt, the gate opens", refused.is_none() && took < fast, &format!("{refused:?} after {took:?}"));
    hosts.turn_ended(v);
    let parked = hosts.parked_of(v);
    let (between, _) = holds(v, parked.as_deref().unwrap_or(&turn));
    std::thread::sleep(Duration::from_secs(125));
    own_turn(&hosts, v, true);
    let (refused, took) = memory_gate(&hosts, v);
    run.result("2b between two turns it holds nothing; the next spoken turn, 125 s later, no input: no prompt", voice_yes(&between) == (false, false, false) && refused.is_none() && took < fast, &format!("between {between:?}; {refused:?} after {took:?}"));

    // 3: the conversation ends: its yes ends at the desktop at once, and a
    // second conversation is asked.
    hosts.turn_ended(v);
    let parked = hosts.parked_of(v);
    hosts.voice_over(None);
    // No rest here: 2b's continued turn showed no prompt and so started
    // no pause between questions; this one is asked at once.
    own_turn(&hosts, v, true);
    run.want("deny", false);
    let (refused, took) = memory_gate(&hosts, v);
    run.result("3 the conversation over (Mute, a call, voice off), then a second one: asked again", parked.is_some() && refused.as_deref() == Some(screen_run::DECLINED) && took > fast, &format!("parked {}; {refused:?} after {took:?}", parked.is_some()));
    hosts.turn_ended(v);
    hosts.set_remembers(v, false);

    // 4: a typed turn in a conversation, nobody at the keyboard: the turn rule.
    std::thread::sleep(Duration::from_secs(35));
    let t = "e2818-vm-typed";
    reader(&hosts, t);
    own_turn(&hosts, t, true);
    run.want("allow", false);
    let (refused, _) = memory_gate(&hosts, t);
    let allowed = refused.is_none();
    hosts.turn_ended(t);
    std::thread::sleep(Duration::from_secs(65));
    own_turn(&hosts, t, false);
    run.want("allow-shot typed-prompt", false);
    let (refused, took) = memory_gate(&hosts, t);
    let (held, _) = holds(t, &hosts.turn_of(t).unwrap_or_default());
    run.result("4a a typed message between two utterances, 65 s later, no input: asked, in one turn's words; its yes is one turn's", allowed && refused.is_none() && took > fast && voice_yes(&held) == (true, true, false), &format!("first yes {allowed}; {refused:?} after {took:?}; {held:?}"));
    hosts.turn_ended(t);
    rest();
    own_turn(&hosts, t, true);
    run.want("deny", false);
    let (refused, took) = memory_gate(&hosts, t);
    run.result("4b the next utterance after the typed message: asked again for the conversation", refused.as_deref() == Some(screen_run::DECLINED) && took > fast, &format!("{refused:?} after {took:?}"));
    hosts.turn_ended(t);
    hosts.set_remembers(t, false);

    // 4c: a message sent with the person's key right after an utterance:
    // another row than the utterance's, so one turn's yes.
    std::thread::sleep(Duration::from_secs(35));
    let key = "e2818-vm-key";
    reader(&hosts, key);
    screen_run::voice_said(key, "the-utterances-row");
    hosts.turn_prompt_of(key, Opener::Own, Some("a-row-sent-with-the-key"));
    hosts.turn_started(key);
    run.want("allow", false);
    let (refused, took) = memory_gate(&hosts, key);
    let (held, _) = holds(key, &hosts.turn_of(key).unwrap_or_default());
    run.result("4c a message sent with the key right after an utterance: asked as one turn, never the conversation's yes", refused.is_none() && took > fast && voice_yes(&held) == (true, true, false), &format!("{refused:?} after {took:?}; {held:?}"));
    hosts.turn_ended(key);
    hosts.set_remembers(key, false);

    // 5: a run that is no reader asks the desktop for a conversation: one
    // turn's yes in one turn's words, and its next turn is asked.
    std::thread::sleep(Duration::from_secs(35));
    let n = "e2818-vm-notreader";
    let first = screen_run::run_id();
    run.want("allow-shot not-a-reader-prompt", false);
    let answer = crate::backend::confirm_screen_run(n, &first, "VM check · not a reader", None, false, Some("vm-conversation"), &|| false);
    let (held, _) = holds(n, &first);
    crate::backend::end_screen_run(n, &first, true);
    std::thread::sleep(Duration::from_secs(65));
    run.want("deny", false);
    let at = Instant::now();
    let next = crate::backend::confirm_screen_run(n, &screen_run::run_id(), "VM check · not a reader", Some(&first), false, Some("vm-conversation"), &|| false);
    let took = at.elapsed();
    run.result("5 not a reader, asking for a conversation: one turn's yes (the plain prompt), the next turn asked", answer == Answer::Allowed && voice_yes(&held) == (true, false, false) && next == Answer::Declined && took > fast, &format!("{answer:?}; {held:?}; next {next:?} after {took:?}"));

    // 6: the tray's Stop between two turns.
    std::thread::sleep(Duration::from_secs(12));
    let p = "e2818-vm-stop";
    reader(&hosts, p);
    own_turn(&hosts, p, true);
    run.want("allow", false);
    let (refused, _) = memory_gate(&hosts, p);
    let allowed = refused.is_none();
    hosts.turn_ended(p);
    let parked = hosts.parked_of(p);
    run.want(&format!("stop {p}"), true);
    let (after, _) = holds(p, parked.as_deref().unwrap_or_default());
    own_turn(&hosts, p, true);
    let (refused, took) = memory_gate(&hosts, p);
    run.result("6 the tray's Stop between two turns: the yes ended at once, the next spoken turn gets no stored frame", allowed && voice_yes(&after) == (false, false, false) && refused.is_some() && took < fast, &format!("first yes {allowed}; {after:?}; {refused:?} after {took:?}"));
    run.want(&format!("unstop {p}"), true);
    hosts.turn_ended(p);
    hosts.set_remembers(p, false);

    // 7 (E2818_LONG): 30 minutes from the yes, by the desktop's clock.
    if long {
        std::thread::sleep(Duration::from_secs(35));
        let l = "e2818-vm-long";
        reader(&hosts, l);
        own_turn(&hosts, l, true);
        run.want("allow", false);
        let given = Instant::now();
        let (refused, _) = memory_gate(&hosts, l);
        let allowed = refused.is_none();
        hosts.turn_ended(l);
        std::thread::sleep(Duration::from_secs(29 * 60).saturating_sub(given.elapsed()));
        own_turn(&hosts, l, true);
        let (refused, took) = memory_gate(&hosts, l);
        run.result("7a 29 minutes after the yes, parked all that time, no input: no prompt", allowed && refused.is_none() && took < fast, &format!("first yes {allowed}; {refused:?} after {took:?} at {:?}", given.elapsed()));
        // In that turn, past the 30th minute: over, in the middle of it.
        std::thread::sleep(Duration::from_secs(30 * 60 + 40).saturating_sub(given.elapsed()));
        let (refused, took) = memory_gate(&hosts, l);
        run.result("7b 30 minutes after the yes, in a turn: the reading ends, no prompt", refused.is_some() && took < fast, &format!("{refused:?} after {took:?} at {:?}", given.elapsed()));
        hosts.turn_ended(l);
        own_turn(&hosts, l, true);
        run.want("deny", false);
        let (refused, took) = memory_gate(&hosts, l);
        run.result("7c the next spoken turn: asked again", refused.as_deref() == Some(screen_run::DECLINED) && took > fast, &format!("{refused:?} after {took:?}"));
        hosts.turn_ended(l);
        hosts.set_remembers(l, false);
        std::thread::sleep(Duration::from_secs(35));
    }

    // 9, 10 (E2818_SUSPEND): the machine sleeps with the screen left
    // unlocked; the time asleep counts against every yes.
    if !suspend.is_empty() {
        std::thread::sleep(Duration::from_secs(12));
        let nap = "e2818-vm-nap";
        let first = screen_run::run_id();
        run.want("allow", false);
        let answer = crate::backend::confirm_screen_run(nap, &first, "VM check · a turn's yes before a sleep", None, false, None, &|| false);
        crate::backend::end_screen_run(nap, &first, true);
        run.want("suspend 150", true);
        run.want("presence", true);
        run.want("deny", false);
        let at = Instant::now();
        let next = crate::backend::confirm_screen_run(nap, &screen_run::run_id(), "VM check · a turn's yes after a sleep", Some(&first), false, None, &|| false);
        let took = at.elapsed();
        run.result("9 a turn's yes parked, the machine asleep 150 s (unlocked), the person back at the keyboard: asked", answer == Answer::Allowed && next == Answer::Declined && took > fast, &format!("{answer:?}; next {next:?} after {took:?}"));
    }
    if suspend == "long" {
        std::thread::sleep(Duration::from_secs(35));
        let z = "e2818-vm-sleep";
        reader(&hosts, z);
        own_turn(&hosts, z, true);
        run.want("allow", false);
        let (refused, _) = memory_gate(&hosts, z);
        let allowed = refused.is_none();
        hosts.turn_ended(z);
        run.want("suspend 1830", true);
        own_turn(&hosts, z, true);
        run.want("deny", false);
        let (refused, took) = memory_gate(&hosts, z);
        run.result("10 the voice conversation's yes, the machine asleep 30.5 minutes (unlocked): asked", allowed && refused.as_deref() == Some(screen_run::DECLINED) && took > fast, &format!("first yes {allowed}; {refused:?} after {took:?}"));
        hosts.turn_ended(z);
        hosts.set_remembers(z, false);
    }

    // 8: the lock between two turns; last, as in the other checks.
    std::thread::sleep(Duration::from_secs(12));
    let k = "e2818-vm-lock";
    reader(&hosts, k);
    own_turn(&hosts, k, true);
    run.want("allow", false);
    let (refused, _) = memory_gate(&hosts, k);
    let allowed = refused.is_none();
    hosts.turn_ended(k);
    let parked = hosts.parked_of(k);
    run.want("lock", true);
    run.want("unlock", true);
    let (after, _) = holds(k, parked.as_deref().unwrap_or_default());
    own_turn(&hosts, k, true);
    run.want("deny", false);
    let (refused, took) = memory_gate(&hosts, k);
    run.result("8 the lock between two turns: the yes ended, the next spoken turn is asked", allowed && voice_yes(&after) == (false, false, false) && refused.as_deref() == Some(screen_run::DECLINED) && took > fast, &format!("first yes {allowed}; {after:?}; {refused:?} after {took:?}"));
    hosts.turn_ended(k);
    hosts.set_remembers(k, false);

    run.line("END");
    assert!(!run.failed.load(std::sync::atomic::Ordering::SeqCst), "a case failed: see RESULT lines");
}

/// #EXP-2818, the real run in the eDE VM: a CALL's own session
/// ([`Hosts::set_call_reader`]). The call itself (the microphone, the
/// voice crate) is not in the VM: what the voice crate tells this crate
/// (`voice_call_began` / `voice_call_ended`) is said here; a call streamed
/// in from a phone cannot be produced in the VM at all: its rule is the
/// first row (a call session without a call on this desk) and the unit
/// tests. Same rig as [`vm_voice_conversation`].
#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_voice_call() {
    let dir = PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR"));
    let run = Arc::new(Run { dir, step: Default::default(), failed: Default::default() });
    let hosts = Arc::new(Hosts::default());
    let fast = Duration::from_secs(2);
    run.line("PROMPTS 2");
    let c = "e2818-vm-call";
    hosts.set_remembers(c, true);
    hosts.set_call_reader(c);
    crate::set_run_origin(c, "queued by another agent session (VM check)", false);

    // c1: a call session, no call on this desk's microphone (streamed in,
    // or started by a program with the member's key).
    own_turn(&hosts, c, true);
    let (refused, took) = memory_gate(&hosts, c);
    run.result("c1 a call's session without a call on this desk's microphone: refused, no prompt", refused.as_deref() == Some(screen_run::MEMORY_CALL_ELSEWHERE) && took < fast, &format!("{refused:?} after {took:?}"));
    hosts.turn_ended(c);

    // c2: this desk's call: one yes for the call; the hang-up in the
    // middle of a turn that reads: the next read refused, no new prompt.
    screen_run::call_here(c, true);
    own_turn(&hosts, c, true);
    run.want("allow", false);
    let (refused, took) = memory_gate(&hosts, c);
    let turn = hosts.turn_of(c).unwrap_or_default();
    let (held, _) = holds(c, &turn);
    let (again, took2) = memory_gate(&hosts, c);
    hosts.voice_over(Some(c));
    screen_run::call_here(c, false);
    let (after, took3) = memory_gate(&hosts, c);
    let (gone, _) = holds(c, &turn);
    run.result("c2 this desk's call: the prompt for the conversation, reads; hang-up mid-turn: the next read refused, no prompt, the yes gone at the desktop", refused.is_none() && took > fast && voice_yes(&held) == (true, true, true) && again.is_none() && took2 < fast && after.as_deref() == Some(screen_run::MEMORY_CALL_ELSEWHERE) && took3 < fast && voice_yes(&gone) == (false, false, false), &format!("{refused:?} after {took:?}; {held:?}; again {again:?}; after the hang-up {after:?} in {took3:?}; {gone:?}"));
    hosts.turn_ended(c);

    // c3: the call again, right away: another conversation, asked.
    rest();
    screen_run::call_here(c, true);
    own_turn(&hosts, c, true);
    run.want("deny", false);
    let (refused, took) = memory_gate(&hosts, c);
    run.result("c3 a call started again right after the hang-up: asked again", refused.as_deref() == Some(screen_run::DECLINED) && took > fast, &format!("{refused:?} after {took:?}"));
    hosts.turn_ended(c);
    screen_run::call_here(c, false);
    hosts.set_remembers(c, false);

    run.line("END");
    assert!(!run.failed.load(std::sync::atomic::Ordering::SeqCst), "a case failed: see RESULT lines");
}

/// #EDE-340, the real run in the eDE VM: the computer-use tray's rows for
/// the screen permissions in force. Same rig as
/// [`vm_a_space_run_on_both_targets`]; the host also opens the tray
/// (`tray <name>` = open it, take a picture, close it) and presses the Stop
/// of its n-th permission row (`stoprow <n> <name>`). The pictures are the
/// proof of what shows; what the run is told is checked here.
#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_tray_rows() {
    let dir = PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR"));
    let run = Arc::new(Run { dir, step: Default::default(), failed: Default::default() });
    let hosts = Arc::new(Hosts::default());
    let fast = Duration::from_secs(2);
    run.want("shot none", true);

    // 1: a voice conversation's yes (no agent space), between two turns.
    let v = "e340-vm-voice";
    reader(&hosts, v);
    own_turn(&hosts, v, true);
    run.want("allow", false);
    let (refused, _) = memory_gate(&hosts, v);
    let given = Instant::now();
    let given_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    hosts.turn_ended(v);
    let parked = hosts.parked_of(v);
    run.want("tray voice-row", true);
    run.result("1 a voice conversation's yes, parked (picture: one row, its time)", refused.is_none() && parked.is_some(), &format!("{refused:?}; given at {given_at}, ends at {}", given_at + 30 * 60));

    // 2: a second run without a space: two rows; its Stop ends it alone.
    rest();
    let n = "e340-vm-second";
    let turn = screen_run::run_id();
    run.want("allow", false);
    let answer = crate::backend::confirm_screen_run(n, &turn, "EXP-7 Fix the sign-in page", None, false, None, &|| false);
    run.want("tray two-rows", true);
    run.want("stoprow 2 after-stop", true);
    let (held, _) = holds(n, &turn);
    let at = Instant::now();
    let again = crate::backend::confirm_screen_run(n, &turn, "EXP-7 Fix the sign-in page", None, false, None, &|| false);
    let took = at.elapsed();
    let reason = held.as_ref().ok().and_then(|held| held.reason.clone());
    run.result("2 Stop on the second row: told taken back, not asked again (picture: the first row stays)", answer == Answer::Allowed && reason.as_deref() == Some("taken_back") && again == Answer::Declined && took < fast, &format!("{answer:?}; {held:?}; again {again:?} after {took:?}"));

    // 3: a run in an agent space: its own row only, until it has a yes.
    rest();
    let a = "e340-vm-space";
    own_space_run(&hosts, a);
    let (shot, _) = timed(&hosts, a, "screenshot", json!({}));
    std::thread::sleep(Duration::from_secs(3));
    run.want("tray space-only", true);
    run.want("allow", false);
    let (reply, _) = timed(&hosts, a, "use_screen", person());
    run.want("tray space-and-permission", true);
    run.want("stoprow 2 space-after-stop", true);
    let (moved, _) = timed(&hosts, a, "mouse_move", json!({ "x": 60, "y": 60 }));
    let (asked, took) = timed(&hosts, a, "use_screen", person());
    let (back, _) = timed(&hosts, a, "screenshot", json!({}));
    run.result("3 a space run: Stop on its permission ends that alone, its next call is refused, its space goes on", ok(&shot) && text(&reply) == screen_run::ON_PERSON && text(&moved) == screen_run::ENDED_THIS_TURN && text(&asked) == screen_run::ENDED_THIS_TURN && took < fast && ok(&back), &format!("{} / {} / {}; space screenshot {}", text(&reply), text(&moved), text(&asked), ok(&back)));
    hosts.turn_ended(a);
    ToolHost::end(&*hosts, a);

    // 4: the conversation's 30 minutes, by the desktop's clock.
    std::thread::sleep(Duration::from_secs(29 * 60 + 30).saturating_sub(given.elapsed()));
    run.want("tray voice-29-30", true);
    std::thread::sleep(Duration::from_secs(30 * 60 + 5).saturating_sub(given.elapsed()));
    run.want("tray voice-30-05", true);
    let (after, _) = holds(v, parked.as_deref().unwrap_or_default());
    run.result("4 30 minutes after the yes: ended (pictures: the row, then none)", voice_yes(&after) == (false, false, false), &format!("{after:?}"));
    hosts.set_remembers(v, false);

    // 5: the lock; last, as in the other checks.
    rest();
    let k = "e340-vm-lock";
    let turn = screen_run::run_id();
    run.want("allow", false);
    let answer = crate::backend::confirm_screen_run(k, &turn, "EXP-8 Check the store pictures", None, false, None, &|| false);
    run.want("tray before-lock", true);
    run.want("lock", true);
    run.want("unlock", true);
    run.want("shot after-lock", true);
    let (after, _) = holds(k, &turn);
    run.result("5 the lock ends it (picture: no icon)", answer == Answer::Allowed && !yes_of(&after).0, &format!("{answer:?}; {after:?}"));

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
    let answer = crate::backend::confirm_screen_run("e2804-vm-desk", &screen_run::run_id(), "VM check · a run on your screen · from your account", None, false, None, &|| false);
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
