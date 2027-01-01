use super::*;
use crate::agent::CodingAgent;
use crate::run_registry::RunKind;
use crate::test_support::{
    canned_server, canned_server_recording, make_deps, temp_dir, FakeWorktrees, REPORT_OK,
    RESOLVE_NONE, SKILLS_NONE,
};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const DEV: &str = "dev-1";

fn session(id: &str, status: &str, device: &str, created_at: &str) -> WorkItem {
    WorkItem {
        id: id.to_string(),
        team_id: Some("team-1".to_string()),
        device_id: Some(device.to_string()),
        cli: Some("claude".to_string()),
        status: Some(status.to_string()),
        title: Some("Code review".to_string()),
        created_at: Some(created_at.to_string()),
        ..WorkItem::default()
    }
}

fn agent(id: &str, status: &str) -> WorkItem {
    WorkItem {
        agent_id: Some("ag-triage".to_string()),
        ..session(id, status, DEV, "2026-10-01T00:00:00Z")
    }
}

fn message(id: &str, session_id: &str, created_at: &str) -> WorkMessage {
    WorkMessage {
        id: id.to_string(),
        session_id: session_id.to_string(),
        author_kind: Some("user".to_string()),
        body: Some(format!("body of {id}")),
        created_at: Some(created_at.to_string()),
        ..WorkMessage::default()
    }
}

/// #EXP-2804: a row the tests' signed-in member (`u-own`) wrote.
fn own(message: WorkMessage) -> WorkMessage {
    WorkMessage { author_id: Some("u-own".to_string()), ..message }
}

fn card(id: &str, session_id: &str, answered: bool) -> WorkMessage {
    WorkMessage {
        author_kind: Some("agent".to_string()),
        body: Some(String::new()),
        card: Some(serde_json::json!({
            "kind": "question", "question": "Which?", "options": ["a", "b"],
            "questionId": "q-1", "answer": "a",
        })),
        answered_at: answered.then(|| "2026-10-02T00:00:05Z".to_string()),
        ..message(id, session_id, "2026-10-02T00:00:00Z")
    }
}

fn consumed(mut row: WorkMessage) -> WorkMessage {
    row.consumed_at = Some("2026-10-02T00:00:09Z".to_string());
    row
}

struct Pass {
    sessions: Vec<WorkItem>,
    messages: Vec<WorkMessage>,
    live: HashMap<String, LiveView>,
    in_flight: HashSet<String>,
    revive_held: HashSet<String>,
    wall_due: HashSet<String>,
    moves: Vec<MoveRecord>,
    sessions_complete: bool,
}

impl Pass {
    fn new(sessions: Vec<WorkItem>, messages: Vec<WorkMessage>) -> Self {
        Self {
            sessions,
            messages,
            live: HashMap::new(),
            in_flight: HashSet::new(),
            revive_held: HashSet::new(),
            wall_due: HashSet::new(),
            moves: Vec::new(),
            sessions_complete: true,
        }
    }

    fn moves(mut self, moves: Vec<MoveRecord>) -> Self {
        self.moves = moves;
        self
    }

    fn live(mut self, id: &str, view: LiveView) -> Self {
        self.live.insert(id.to_string(), view);
        self
    }

    fn run(&self) -> Vec<PickupAction> {
        plan(PickupInput {
            device_id: DEV,
            sessions: &self.sessions,
            messages: &self.messages,
            live: &self.live,
            in_flight: &self.in_flight,
            revive_held: &self.revive_held,
            wall_due: &self.wall_due,
            moves: &self.moves,
            member_inputs: &MemberInputs::default(),
            sessions_complete: self.sessions_complete,
        })
    }
}

fn handed(ids: &[&str]) -> LiveView {
    LiveView { handed: ids.iter().map(|id| id.to_string()).collect(), ..LiveView::default() }
}

// ---- plan ----

/// EXP-1341: a persistent root (an agent) on this device, running or
/// idle with no engine and nothing pending, is revived; a chat, a
/// child, another device's row, a queued/ended row, a live or in-flight
/// one and one the registry holds are not.
/// #EXP-2144: while a host drains, nothing that starts a turn leaves a
/// pass; ends and card answers do, and the plan itself still holds every
/// message for the pass after.
#[test]
fn held_turns_stay_planned_and_unexecuted() {
    let deliver = || PickupAction::Deliver { session_id: "s".into(), messages: vec![message("m", "s", "1")] };
    let kill = || PickupAction::Kill { session_id: "s".into() };
    let answer = || PickupAction::Answer {
        session_id: "s".into(),
        message_id: "m".into(),
        question_id: "q".into(),
        card: serde_json::json!({}),
    };
    let launch = || PickupAction::Launch { session: session("q", "queued", "d", "1") };
    let all = || vec![kill(), launch(), deliver(), answer()];
    let mut actions = all();
    drop_held_turns(&mut actions);
    assert_eq!(actions, all());
    assert!(hold_turns(true));
    let mut actions = all();
    drop_held_turns(&mut actions);
    assert!(hold_turns(false));
    assert!(!hold_turns(false), "unchanged");
    assert_eq!(actions, vec![kill(), answer()]);
}

/// #EXP-2354: under the machine's memory floor no engine starts (a
/// queued launch, a resume, a revive, a continuation, a switch); the
/// rest of the pass goes on, each held session is told once with the
/// numbers, and the hold lifts only above the floor plus hysteresis.
#[test]
fn engine_starts_wait_for_memory_and_go_by_themselves() {
    const GB: u64 = 1 << 30;
    let floor = Some(8 * GB);
    let deliver = || PickupAction::Deliver { session_id: "live".into(), messages: vec![message("m", "live", "1")] };
    let kill = || PickupAction::Kill { session_id: "gone".into() };
    let launch = || PickupAction::Launch { session: session("q", "queued", "d", "1") };
    let resume = || PickupAction::Resume { session: session("r", "idle", "d", "1"), messages: vec![message("m2", "r", "2")] };
    let revive = || PickupAction::Revive { session: agent("a", SESSION_STATUS_IDLE) };
    let cont = || PickupAction::Continue { session: session("c", "running", "d", "1") };
    let switch = || PickupAction::Switch { session: session("w", "running", "d", "1"), account: "acc".into(), messages: vec![] };
    let all = || vec![kill(), launch(), resume(), revive(), cont(), switch(), deliver()];
    let mut hold = crate::memory_guard::MemoryHold::default();
    // Room: everything goes.
    let mut actions = all();
    assert!(hold_for_memory(&mut hold, &mut actions, Some(20 * GB), floor).is_empty());
    assert_eq!(actions, all());
    // 5.2 GB: only what starts no engine goes; each held one is told.
    let mut actions = all();
    let told = hold_for_memory(&mut hold, &mut actions, Some(5_583_457_484), floor);
    assert_eq!(actions, vec![kill(), deliver()]);
    let reason = "This device has 5.2 GB of memory available (needs 8 GB): this session starts by itself once there is room.";
    assert_eq!(
        told,
        ["q", "r", "a", "c", "w"].iter().map(|id| (id.to_string(), reason.to_string())).collect::<Vec<_>>()
    );
    // The next pass plans them again: held, never told twice (also just
    // above the floor: the hysteresis).
    let mut actions = all();
    assert!(hold_for_memory(&mut hold, &mut actions, Some(8 * GB + GB / 2), floor).is_empty());
    assert_eq!(actions, vec![kill(), deliver()]);
    // Room again: they start by themselves.
    let mut actions = all();
    assert!(hold_for_memory(&mut hold, &mut actions, Some(10 * GB), floor).is_empty());
    assert_eq!(actions, all());
    // No reading, or the guard off: never held.
    let mut actions = all();
    assert!(hold_for_memory(&mut hold, &mut actions, None, floor).is_empty());
    assert!(hold_for_memory(&mut hold, &mut actions, Some(GB), None).is_empty());
    assert_eq!(actions, all());
}

#[test]
fn plan_revives_a_persistent_root_once_its_device_is_back() {
    let running = agent("a1", SESSION_STATUS_RUNNING);
    let idle = agent("a2", SESSION_STATUS_IDLE);
    let ended = agent("a3", SESSION_STATUS_ENDED);
    let mut child = agent("a4", SESSION_STATUS_IDLE);
    child.parent_id = Some("a1".to_string());
    child.root_id = Some("a1".to_string());
    let mut elsewhere = agent("a5", SESSION_STATUS_IDLE);
    elsewhere.device_id = Some("dev-2".to_string());
    let chat = session("t1", SESSION_STATUS_IDLE, DEV, "2026-10-01T00:00:00Z");
    let held = agent("a6", SESSION_STATUS_IDLE);
    let live = agent("a7", SESSION_STATUS_RUNNING);
    let flying = agent("a8", SESSION_STATUS_IDLE);
    let mut pass = Pass::new(
        vec![running, idle, ended, child, elsewhere, chat, held, live, flying],
        Vec::new(),
    )
    .live("a7", LiveView::default());
    pass.revive_held.insert("a6".to_string());
    pass.in_flight.insert("a8".to_string());
    let revived: Vec<String> = pass
        .run()
        .into_iter()
        .filter_map(|action| match action {
            PickupAction::Revive { session } => Some(session.id),
            _ => None,
        })
        .collect();
    assert_eq!(revived, vec!["a1", "a2"]);
}

/// EXP-1374: an interrupted row (`blocked` = `device_offline` |
/// `restarted` with `resume: true`).
fn interrupted(mut row: WorkItem, kind: &str, resume: Option<bool>) -> WorkItem {
    row.blocked = Some(match resume {
        Some(resume) => serde_json::json!({ "kind": kind, "resume": resume }),
        None => serde_json::json!({ "kind": kind }),
    });
    row
}

fn continued(pass: &Pass) -> Vec<String> {
    pass.run()
        .into_iter()
        .filter_map(|action| match action {
            PickupAction::Continue { session } => Some(session.id),
            _ => None,
        })
        .collect()
}

/// EXP-2099: a usage wall's passed reset continues a row with no engine,
/// persistent or not, whatever ran here before; never a live, ended or
/// other device's one, and a newer input wins.
#[test]
fn plan_continues_a_run_whose_usage_wall_reset() {
    let at = "2026-10-01T00:00:00Z";
    let row = |id: &str| session(id, SESSION_STATUS_IDLE, DEV, at);
    let mut pass = Pass::new(
        vec![
            row("t1"),
            agent("a1", SESSION_STATUS_IDLE),
            row("held"),
            session("ended", SESSION_STATUS_ENDED, DEV, at),
            session("moved", SESSION_STATUS_IDLE, "dev-2", at),
            row("live"),
            row("spoken"),
            row("other"),
        ],
        vec![message("m1", "spoken", "2026-10-02T00:00:00Z")],
    )
    .live("live", LiveView::default());
    pass.revive_held.insert("held".to_string());
    pass.wall_due =
        ["t1", "a1", "held", "ended", "moved", "live", "spoken"].into_iter().map(str::to_string).collect();
    let mut ids = continued(&pass);
    ids.sort();
    assert_eq!(ids, vec!["a1", "held", "t1"]);
}

/// EXP-2099: the continuation resumes the recorded run with the wall
/// prompt; the kept reset is the engine's to drop (its turn's start), so
/// a process that dies before that tries again, up to the cap.
#[test]
fn a_passed_wall_reset_resumes_the_session_with_the_wall_prompt() {
    let dir = temp_dir("pickup-wall");
    let base = canned_server(vec![
        (200, BRIEF_OK.to_string()), (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let row = session("sess-1", SESSION_STATUS_IDLE, DEV, "t");
    let now = eagent::wire::activity::now_unix_millis();
    crate::wall_resume::set(&dir.0, "sess-1", Some(now + 60_000));
    assert!(host.deps.live.wall_due(&dir.0).is_empty(), "the wall still stands");
    continue_interrupted(&row, &host.deps).unwrap();
    assert!(host.spawned.lock().unwrap().is_empty());
    crate::wall_resume::set(&dir.0, "sess-1", Some(now - 120_000));
    host.deps.live.settle_revive("sess-1");
    assert!(host.deps.live.wall_due(&dir.0).contains("sess-1"), "an engine that ran here never holds it");
    continue_interrupted(&row, &host.deps).unwrap();
    let spawned = host.spawned.lock().unwrap().clone();
    assert_eq!(spawned.len(), 1);
    assert!(spawned[0].prompt.as_deref().unwrap().ends_with(eagent::engine::wall_resume::WALL_RESUME_PROMPT));
    // Live now: nothing more.
    continue_interrupted(&row, &host.deps).unwrap();
    assert_eq!(host.spawned.lock().unwrap().len(), 1);
}

/// #EXP-2335: a start memory refused (6377ebbf, 2026-12-03 00:26 UTC,
/// then idle for four hours) goes again by itself with the memory
/// prompt once its cgroup has room; the spawn drops the wait, so a live
/// run is never continued twice.
#[test]
fn a_start_memory_refused_resumes_by_itself_once_there_is_room() {
    let dir = temp_dir("pickup-memory-wait");
    let base = canned_server(vec![
        (200, BRIEF_OK.to_string()), (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let row = session("sess-1", SESSION_STATUS_IDLE, DEV, "t");
    // A cgroup this host does not have never holds the wait (the
    // pressure itself is `memory_wait::has_room`'s, tested there).
    crate::memory_wait::set(&dir.0, "sess-1", "exp-test-no-such.slice");
    assert!(host.deps.live.wall_due(&dir.0).contains("sess-1"));
    continue_interrupted(&row, &host.deps).unwrap();
    let spawned = host.spawned.lock().unwrap().clone();
    assert_eq!(spawned.len(), 1);
    assert!(spawned[0].prompt.as_deref().unwrap().ends_with(MEMORY_RESUME_PROMPT));
    assert_eq!(crate::memory_wait::get(&dir.0, "sess-1"), None, "the spawn dropped the wait");
    continue_interrupted(&row, &host.deps).unwrap();
    assert_eq!(host.spawned.lock().unwrap().len(), 1);
}

/// EXP-1374: a non-persistent row its device left mid-turn continues
/// by itself; not without the resume flag, not for another kind, not
/// for a persistent root (it keeps Revive), not live/in flight/held.
#[test]
fn plan_continues_an_interrupted_mid_turn_run() {
    let at = "2026-10-01T00:00:00Z";
    let offline = interrupted(session("t1", SESSION_STATUS_IDLE, DEV, at), "device_offline", Some(true));
    let restarted = interrupted(session("t2", SESSION_STATUS_RUNNING, DEV, at), "restarted", Some(true));
    let no_resume = interrupted(session("t3", SESSION_STATUS_IDLE, DEV, at), "restarted", Some(false));
    let absent_resume = interrupted(session("t4", SESSION_STATUS_IDLE, DEV, at), "device_offline", None);
    let stuck = interrupted(session("t5", SESSION_STATUS_IDLE, DEV, at), "stuck", Some(true));
    let elsewhere = interrupted(session("t6", SESSION_STATUS_IDLE, "dev-2", at), "restarted", Some(true));
    let ended = interrupted(session("t7", SESSION_STATUS_ENDED, DEV, at), "restarted", Some(true));
    let held = interrupted(session("t8", SESSION_STATUS_IDLE, DEV, at), "restarted", Some(true));
    let live = interrupted(session("t9", SESSION_STATUS_RUNNING, DEV, at), "restarted", Some(true));
    let persistent = interrupted(agent("a1", SESSION_STATUS_IDLE), "restarted", Some(true));
    let mut pass = Pass::new(
        vec![offline, restarted, no_resume, absent_resume, stuck, elsewhere, ended, held, live, persistent],
        Vec::new(),
    )
    .live("t9", LiveView::default());
    pass.revive_held.insert("t8".to_string());
    assert_eq!(continued(&pass), vec!["t1", "t2"]);
    // The persistent root keeps its Revive.
    assert!(pass
        .run()
        .iter()
        .any(|action| matches!(action, PickupAction::Revive { session } if session.id == "a1")));
}

/// EXP-1489: a team agent a restart cut mid-turn (an update) revives
/// WITH the continuation turn; one that was between turns, or flagged
/// without resume, revives silently and waits.
#[test]
fn a_persistent_root_cut_mid_turn_revives_with_its_continuation() {
    let cut = interrupted(agent("a1", SESSION_STATUS_IDLE), "restarted", Some(true));
    let pass = Pass::new(vec![cut.clone()], Vec::new());
    assert!(pass
        .run()
        .iter()
        .any(|action| matches!(action, PickupAction::Revive { session } if session.id == "a1")));
    assert_eq!(
        revive_prompt(&cut),
        "Your run was interrupted (runner restarted) and continues now. Pick up exactly where you left off."
    );
    assert_eq!(revive_prompt(&agent("a2", SESSION_STATUS_IDLE)), "");
    let unresumable = interrupted(agent("a3", SESSION_STATUS_IDLE), "restarted", Some(false));
    assert_eq!(revive_prompt(&unresumable), "");
}

/// EXP-1374: once per absence — the registry's hold (an engine that ran
/// here, or a settled attempt) keeps the next pass from continuing it
/// again.
#[test]
fn plan_continues_once_per_absence() {
    let row = interrupted(
        session("t1", SESSION_STATUS_IDLE, DEV, "2026-10-01T00:00:00Z"),
        "restarted",
        Some(true),
    );
    let mut pass = Pass::new(vec![row], Vec::new());
    assert_eq!(continued(&pass), vec!["t1"]);
    let live = LiveRegistry::default();
    live.settle_revive("t1");
    pass.revive_held = live.revive_held();
    assert!(continued(&pass).is_empty());
}

/// EXP-1374: a pending input wins — the row Resumes on it (its report
/// clears the flag), never a Continue as well.
#[test]
fn plan_resumes_an_interrupted_run_with_pending_input() {
    let row = interrupted(
        session("t1", SESSION_STATUS_IDLE, DEV, "2026-10-01T00:00:00Z"),
        "device_offline",
        Some(true),
    );
    let actions = Pass::new(vec![row], vec![message("m1", "t1", "2026-10-02T00:00:00Z")]).run();
    assert_eq!(actions.len(), 1);
    assert!(matches!(&actions[0], PickupAction::Resume { session, .. } if session.id == "t1"));
}

#[test]
fn continue_prompt_names_the_reason() {
    assert_eq!(
        continue_prompt("device_offline"),
        "Your run was interrupted (device offline) and continues now. Pick up exactly where you left off."
    );
    assert!(continue_prompt("restarted").contains("(runner restarted)"));
}

/// NEW-5: the startup re-claim never leaves a dead turn silent — a
/// mid-turn row continues, a pending input replays, a `running` row
/// between turns goes idle.
#[test]
fn reclaim_steps_cover_every_left_behind_row() {
    let row = |status: &str, busy: bool| WorkItem {
        id: "s".to_string(),
        status: Some(status.to_string()),
        busy,
        ..WorkItem::default()
    };
    assert_eq!(reclaim_step(&row("running", true), false, true), ReclaimStep::Continue);
    assert_eq!(reclaim_step(&row("idle", true), false, true), ReclaimStep::Continue);
    assert_eq!(reclaim_step(&row("running", true), true, true), ReclaimStep::Replay);
    assert_eq!(reclaim_step(&row("idle", false), true, true), ReclaimStep::Replay);
    assert_eq!(reclaim_step(&row("running", false), false, true), ReclaimStep::Idle);
    assert_eq!(reclaim_step(&row("idle", false), false, true), ReclaimStep::Waiting);
}

/// EXP-1374 (FEED-135): a row claimed but never spawned here (no run
/// record) says so instead of going idle in silence; a pending input
/// still replays (a fresh launch from its brief), an idle one waits.
#[test]
fn a_claimed_row_that_never_started_is_unstarted() {
    let row = |status: &str, busy: bool| WorkItem {
        id: "s".to_string(),
        status: Some(status.to_string()),
        busy,
        ..WorkItem::default()
    };
    assert_eq!(reclaim_step(&row("running", false), false, false), ReclaimStep::Unstarted);
    assert_eq!(reclaim_step(&row("running", true), false, false), ReclaimStep::Unstarted);
    assert_eq!(reclaim_step(&row("idle", true), false, false), ReclaimStep::Unstarted);
    assert_eq!(reclaim_step(&row("running", false), true, false), ReclaimStep::Replay);
    assert_eq!(reclaim_step(&row("idle", false), false, false), ReclaimStep::Waiting);
}

/// FEED-153: a record `prepare` wrote for a run that never got an agent
/// session (the host died mid-start, after the claim consumed the
/// brief) counts as no record — the row is Unstarted (said, idled),
/// never a silent `running → idle`; one that had a session is a record.
#[test]
fn a_record_without_an_agent_session_reclaims_as_unstarted() {
    let dir = temp_dir("pickup-reclaim-unstarted");
    assert!(!reclaim_recorded(&dir.0, "s1"), "no record");
    crate::run_registry::record(&dir.0, record(&dir.0, "s1"));
    assert!(!reclaim_recorded(&dir.0, "s1"), "prepared, never a session");
    let running = WorkItem { id: "s1".to_string(), status: Some("running".to_string()), ..WorkItem::default() };
    assert_eq!(reclaim_step(&running, false, reclaim_recorded(&dir.0, "s1")), ReclaimStep::Unstarted);
    crate::run_registry::record(
        &dir.0,
        RunRecord { acp_session_id: Some("acp-1".to_string()), ..record(&dir.0, "s1") },
    );
    assert!(reclaim_recorded(&dir.0, "s1"));
    assert_eq!(reclaim_step(&running, false, reclaim_recorded(&dir.0, "s1")), ReclaimStep::Idle);
    crate::run_registry::record(
        &dir.0,
        RunRecord { agent_native_session_id: Some("native-1".to_string()), ..record(&dir.0, "s2") },
    );
    assert!(reclaim_recorded(&dir.0, "s2"));
}

/// #EXP-1412: a long run whose record "Keep session history" pruned did
/// start: never "Could not start". A pruned record that never had an
/// agent session leaves nothing, and a new record of the session (a
/// fresh claim, not started yet) replaces the mark.
#[test]
fn a_pruned_run_is_not_unstarted() {
    let dir = temp_dir("pickup-reclaim-pruned");
    let aged = |id: &str, acp: Option<&str>| RunRecord {
        acp_session_id: acp.map(str::to_string),
        host_pid: None,
        recorded_at: 1,
        ..record(&dir.0, id)
    };
    crate::run_registry::record(&dir.0, aged("ran", Some("acp-1")));
    crate::run_registry::record(&dir.0, aged("prepared", None));
    assert_eq!(crate::run_registry::prune_older_than(&dir.0, 100), 2);
    assert!(crate::run_registry::get(&dir.0, "ran").is_none());
    assert!(reclaim_recorded(&dir.0, "ran"));
    assert!(!reclaim_recorded(&dir.0, "prepared"));
    assert!(!reclaim_recorded(&dir.0, "other"));
    let row = |id: &str, status: &str, busy: bool| WorkItem {
        id: id.to_string(),
        status: Some(status.to_string()),
        busy,
        ..WorkItem::default()
    };
    let step = |row: &WorkItem| reclaim_step(row, false, reclaim_recorded(&dir.0, &row.id));
    assert_eq!(step(&row("ran", "running", false)), ReclaimStep::Idle);
    assert_eq!(step(&row("ran", "running", true)), ReclaimStep::Continue);
    assert_eq!(step(&row("prepared", "running", false)), ReclaimStep::Unstarted);
    // No run to continue from: the mid-turn leg idles it, in silence.
    assert!(crate::run_registry::get(&dir.0, "ran").is_none());
    crate::run_registry::record(&dir.0, record(&dir.0, "ran"));
    assert!(!reclaim_recorded(&dir.0, "ran"), "a new record replaces the mark");
}

/// #EXP-1412: a busy row with no record and a pending input replays; it
/// never says "Could not start" (the replay starts it).
#[test]
fn a_busy_row_with_no_record_and_a_pending_input_replays() {
    let row = WorkItem {
        id: "s".to_string(),
        status: Some("running".to_string()),
        busy: true,
        ..WorkItem::default()
    };
    assert_eq!(reclaim_step(&row, true, false), ReclaimStep::Replay);
}

/// EXP-1341: a pending message wakes a persistent root through Resume
/// (the message is its turn), never a second Revive.
#[test]
fn plan_resumes_rather_than_revives_with_a_pending_message() {
    let actions = Pass::new(
        vec![agent("a1", SESSION_STATUS_IDLE)],
        vec![message("m1", "a1", "2026-10-02T00:00:00Z")],
    )
    .run();
    assert_eq!(actions.len(), 1);
    assert!(matches!(&actions[0], PickupAction::Resume { session, .. } if session.id == "a1"));
}

/// EXP-1341: once per absence — an engine that ran here settles the
/// root for good; a failed attempt backs off, and gives up after
/// MAX_LAUNCH_ATTEMPTS.
#[test]
fn the_registry_holds_a_revived_root() {
    let live = LiveRegistry::default();
    assert!(live.revive_held().is_empty());
    assert_eq!(live.note_revive("a1"), 1);
    assert!(live.revive_held().contains("a1"), "backing off");
    live.settle_revive("a2");
    assert!(live.revive_held().contains("a2"));
    // The backoff grows and is capped.
    assert_eq!(revive_backoff(1), std::time::Duration::from_secs(30));
    assert_eq!(revive_backoff(2), std::time::Duration::from_secs(60));
    assert_eq!(revive_backoff(9), std::time::Duration::from_secs(480));
    // Past the backoff a failed root is offered again, until it gave up.
    locked(&live.revives).get_mut("a1").unwrap().not_before = std::time::Instant::now();
    assert!(!live.revive_held().contains("a1"));
    locked(&live.revives).get_mut("a1").unwrap().attempts = MAX_LAUNCH_ATTEMPTS;
    assert!(live.revive_held().contains("a1"));
}

/// EXP-1329: a child's end, as the server posts it on the PARENT.
fn report(id: &str, parent: &str, child: &str, summary: &str) -> WorkMessage {
    WorkMessage {
        author_kind: Some("agent".to_string()),
        author_session_id: Some(child.to_string()),
        body: Some(summary.to_string()),
        card: Some(serde_json::json!({"kind": "report", "sessionId": child, "summary": summary})),
        ..message(id, parent, "2026-10-02T00:00:05Z")
    }
}

/// EXP-1458: sealed rows reach the agent OPENED — a person's body, a
/// child's report summary and message under its opened title — and a
/// row this install cannot open reads the locked placeholder, never
/// ciphertext. The same on a wake (Resume) and a live delivery.
#[test]
fn sealed_inputs_reach_the_agent_opened() {
    use crate::sealing::{self, test_support};
    let _serial = test_support::serial();
    let fake = test_support::install_fake();
    let parent = WorkItem { root_id: Some("sp".to_string()), ..session("sp", "idle", DEV, "2026-10-01T00:00:00Z") };
    let mut child = WorkItem {
        parent_id: Some("sp".to_string()),
        root_id: Some("sp".to_string()),
        title: Some("Session".to_string()),
        ..session("sc", "ended", DEV, "2026-10-01T00:00:01Z")
    };
    fake.keyring.note_sessions(&[parent.clone(), child.clone()]);
    child.sealed_title = Some(sealing::seal_body("sp", "Fix the cart").unwrap());
    let sealed = |text: &str| sealing::seal_body_for_session("sp", text).unwrap();
    let person = WorkMessage { body: Some(sealed("hello sealed")), ..message("sm1", "sp", "2026-10-02T00:00:01Z") };
    let report = WorkMessage {
        body: Some(sealed("Opened PR #12.")),
        card: Some(sealing::seal_card_for_session(
            "sp",
            &serde_json::json!({"kind": "report", "sessionId": "sc", "summary": "Opened PR #12."}),
        ).unwrap()),
        ..report("sr1", "sp", "sc", "")
    };
    assert!(report.card.as_ref().unwrap().get("summary").is_none());
    let asked = WorkMessage {
        author_kind: Some("agent".to_string()),
        author_session_id: Some("sc".to_string()),
        body: Some(sealed("Which branch?")),
        ..message("sq1", "sp", "2026-10-02T00:00:06Z")
    };
    let foreign = sealing::generate_tree_key();
    let locked_row = WorkMessage {
        body: Some(enet_core::sealed::seal_body(&foreign.public, 1, "not for us").unwrap()),
        ..message("sl1", "sp", "2026-10-02T00:00:07Z")
    };
    // #EXP-2069: a pressed view's sealed action card opens like any card.
    let action = serde_json::json!({"kind": "action", "name": "reply", "context": null, "surfaceId": "m:m1#1", "block": "m:m1#1", "messageId": "m1"});
    let pressed = WorkMessage {
        body: Some(sealed("Ship it")),
        card: Some(sealing::seal_card_for_session("sp", &action).unwrap()),
        ..message("sa1", "sp", "2026-10-02T00:00:08Z")
    };
    assert!(pressed.card.as_ref().unwrap().get("name").is_none());
    let rows = vec![person, report, asked, locked_row, pressed];
    let expected = vec![
        "hello sealed".to_string(),
        "Report from Fix the cart (session sc, ended): Opened PR #12.".to_string(),
        "Message from Fix the cart (session sc): Which branch?".to_string(),
        sealing::LOCKED_TEXT.to_string(),
        "[action] {\"name\":\"reply\",\"surfaceId\":\"m:m1#1\",\"block\":\"m:m1#1\",\"messageId\":\"m1\",\"context\":null}\nShip it".to_string(),
    ];
    let bodies = |messages: &[WorkMessage]| messages.iter().map(|m| m.body.clone().unwrap_or_default()).collect::<Vec<_>>();

    let woke = Pass::new(vec![parent.clone(), child.clone()], rows.clone()).run();
    let live = Pass::new(vec![parent, child], rows).live("sp", LiveView::default()).run();
    sealing::uninstall();
    let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
    assert_eq!(bodies(messages), expected);
    let [PickupAction::Deliver { messages, .. }] = live.as_slice() else { panic!("{live:?}") };
    assert_eq!(bodies(messages), expected);
}

/// #EXP-1479: the desktop's sync store opens a sealed row IN PLACE; one
/// that arrived before this install held its tree key reads `noKey`
/// (body empty). It is never handed on as an empty turn (the resume said
/// "Nothing has been asked yet" and consumed the person's answer
/// unread): it waits, and once the store re-opens it the same message
/// wakes the session with its text. One that can never open reads the
/// locked placeholder, never an empty turn.
/// #FEED-350: a pending input held for its key is said in the log once
/// per message (the server only sees "Not picked up").
#[test]
fn a_message_waiting_for_its_key_is_said_once() {
    let row = session("sk-said", "idle", DEV, "2026-10-01T00:00:00Z");
    let locked = WorkMessage {
        body: Some(String::new()),
        seal: Some(SealState::Locked),
        ..message("mk-said", "sk-said", "2026-10-02T00:00:01Z")
    };
    assert!(Pass::new(vec![row.clone()], vec![locked.clone()]).run().is_empty());
    assert!(!super::note_awaiting_key(&locked), "the pass said it already");
    let other = WorkMessage { id: "mk-said-2".to_string(), ..locked };
    assert!(super::note_awaiting_key(&other), "a new message is said");
}

#[test]
fn a_message_waiting_for_its_key_is_held_not_consumed_empty() {
    let row = session("sk", "idle", DEV, "2026-10-01T00:00:00Z");
    let locked = WorkMessage {
        body: Some(String::new()),
        seal: Some(SealState::Locked),
        ..message("mk", "sk", "2026-10-02T00:00:01Z")
    };
    let waiting = Pass::new(vec![row.clone()], vec![locked.clone()]).run();
    assert!(waiting.is_empty(), "held until its key arrives: {waiting:?}");
    let live = Pass::new(vec![row.clone()], vec![locked.clone()]).live("sk", LiveView::default()).run();
    assert!(live.is_empty(), "never delivered empty to a live engine either: {live:?}");

    let opened = WorkMessage {
        body: Some("all but not 4".to_string()),
        seal: Some(SealState::Opened),
        ..locked.clone()
    };
    let woke = Pass::new(vec![row.clone()], vec![opened]).run();
    let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
    assert_eq!(messages.iter().map(|m| m.body.as_deref()).collect::<Vec<_>>(), vec![Some("all but not 4")]);

    let unreadable = WorkMessage { seal: Some(SealState::Unreadable), ..locked };
    let woke = Pass::new(vec![row], vec![unreadable]).run();
    let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
    assert_eq!(messages[0].body.as_deref(), Some(crate::sealing::LOCKED_TEXT));
}

/// #EXP-2086: the daemon plans over RAW sealed rows. A pass ~90 ms after
/// a daemon start ran before its key holder was up, opened nothing, and
/// handed the engine the locked placeholder as the member's message
/// (consumed with it). A row that stays shut for want of its KEY waits
/// instead, on a wake and on a live delivery alike, and the pass after
/// the holder registered hands on the real text.
#[test]
fn a_raw_sealed_message_waits_for_the_key_holder_never_the_placeholder() {
    use crate::sealing::{self, test_support};
    let _serial = test_support::serial();
    let fake = test_support::install_fake();
    let row = WorkItem { root_id: Some("sr".to_string()), ..session("sr", "idle", DEV, "2026-10-01T00:00:00Z") };
    fake.keyring.note_sessions(std::slice::from_ref(&row));
    let sealed = WorkMessage {
        body: Some(sealing::seal_body("sr", "Ship the fix").unwrap()),
        ..message("mr", "sr", "2026-10-02T00:00:01Z")
    };
    // The daemon just started: no key holder yet.
    sealing::uninstall();
    let early = Pass::new(vec![row.clone()], vec![sealed.clone()]).run();
    let early_live = Pass::new(vec![row.clone()], vec![sealed.clone()]).live("sr", LiveView::default()).run();
    // The holder registers (it brings the install's keys).
    sealing::install(fake.clone());
    let woke = Pass::new(vec![row], vec![sealed]).run();
    sealing::uninstall();
    assert!(early.is_empty(), "held until the key holder is up: {early:?}");
    assert!(early_live.is_empty(), "never delivered locked to a live engine either: {early_live:?}");
    let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
    assert_eq!(messages.iter().map(|m| m.body.as_deref()).collect::<Vec<_>>(), vec![Some("Ship the fix")]);
}

/// #EXP-2086: a wake that fetches its brief before the daemon's key
/// holder is up waits for the COMING holder (bounded), so a sealed
/// request opens instead of reading the locked placeholder.
#[test]
fn a_brief_fetched_before_the_key_holder_is_up_waits_for_it() {
    use crate::sealing::{self, test_support};
    let _serial = test_support::serial();
    let fake = test_support::install_fake();
    let row = WorkItem { root_id: Some("sb".to_string()), ..session("sb", "idle", DEV, "2026-10-01T00:00:00Z") };
    fake.keyring.note_sessions(std::slice::from_ref(&row));
    let envelope = sealing::seal_body("sb", "Align the sidebar").unwrap();
    sealing::uninstall();
    sealing::note_sessions(std::slice::from_ref(&row));
    sealing::expect_service(true);
    sealing::set_service_wait(std::time::Duration::from_secs(10));
    let (base, _requests) = canned_server_recording(vec![(
        200,
        format!(r#"{{"result":{{"data":{{"brief":"Wait for the next message.","sealedText":"{envelope}","teamPrompt":null,"agentInstructions":null,"parentBranch":null}}}}}}"#),
    )]);
    let trpc = api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into())));
    let holder = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        sealing::install(fake);
    });
    let brief = fetch_brief(&trpc, "sb", DEV, None);
    holder.join().unwrap();
    sealing::uninstall();
    sealing::expect_service(false);
    sealing::set_service_wait(sealing::SERVICE_WAIT);
    assert_eq!(brief.unwrap().brief, "## Request\n\nAlign the sidebar");
}

/// FEED-180: a SEALED message's attachments (clear `attachment_ids`, the
/// server cannot append their lines to a sealed body) reach the agent as
/// image embeds after the opened text, on a wake and a live delivery
/// alike; a plaintext body that already names its attachment is left
/// alone.
#[test]
fn sealed_attachments_reach_the_agent() {
    use crate::sealing::{self, test_support};
    let _serial = test_support::serial();
    let fake = test_support::install_fake();
    let row = WorkItem { root_id: Some("si".to_string()), ..session("si", "idle", DEV, "2026-10-01T00:00:00Z") };
    fake.keyring.note_sessions(std::slice::from_ref(&row));
    const SHOT: &str = "11111111-2222-3333-4444-555555555555";
    const PLAIN: &str = "66666666-7777-8888-9999-000000000000";
    let sealed = WorkMessage {
        body: Some(sealing::seal_body("si", "cant answer plan: [Image #1] newest IDE").unwrap()),
        attachment_ids: vec![SHOT.to_string()],
        ..message("sm1", "si", "2026-10-02T00:00:01Z")
    };
    let plain_body = format!("see\n\n![a.png](/api/attachments/{PLAIN})");
    let plain = WorkMessage {
        body: Some(plain_body.clone()),
        attachment_ids: vec![PLAIN.to_string()],
        ..message("sm2", "si", "2026-10-02T00:00:02Z")
    };
    let rows = vec![sealed, plain];
    let woke = Pass::new(vec![row.clone()], rows.clone()).run();
    let live = Pass::new(vec![row], rows).live("si", LiveView::default()).run();
    sealing::uninstall();
    let expected = vec![
        format!("cant answer plan: [Image #1] newest IDE\n\n![image](/api/attachments/{SHOT})"),
        plain_body,
    ];
    let bodies = |messages: &[WorkMessage]| messages.iter().map(|m| m.body.clone().unwrap_or_default()).collect::<Vec<_>>();
    let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
    assert_eq!(bodies(messages), expected);
    let [PickupAction::Deliver { messages, .. }] = live.as_slice() else { panic!("{live:?}") };
    assert_eq!(bodies(messages), expected);
}

/// #EXP-1584: Start coding with an agent picked forwards the issue into
/// its existing conversation: the message's `issue_brief` (identifier,
/// title, description) reaches the agent after the body, sealed or
/// plaintext, on a wake and a live delivery alike.
#[test]
fn forwarded_issues_reach_the_agent() {
    use crate::sealing::{self, test_support};
    let _serial = test_support::serial();
    let fake = test_support::install_fake();
    let row = WorkItem { root_id: Some("si".to_string()), ..session("si", "idle", DEV, "2026-10-01T00:00:00Z") };
    fake.keyring.note_sessions(std::slice::from_ref(&row));
    const BRIEF: &str = "## Issues\n\n- EXP-1584 Agent picks drop the issue\n\n### EXP-1584\n\nThe agent only got the prompt.";
    let sealed = WorkMessage {
        body: Some(sealing::seal_body("si", "Please look.").unwrap()),
        issue_brief: Some(BRIEF.to_string()),
        ..message("fm1", "si", "2026-10-02T00:00:01Z")
    };
    let plain = WorkMessage {
        body: Some("Link #EXP-1584".to_string()),
        issue_brief: Some(BRIEF.to_string()),
        ..message("fm2", "si", "2026-10-02T00:00:02Z")
    };
    let rows = vec![sealed, plain];
    let woke = Pass::new(vec![row.clone()], rows.clone()).run();
    let live = Pass::new(vec![row], rows).live("si", LiveView::default()).run();
    sealing::uninstall();
    let expected = vec![format!("Please look.\n\n{BRIEF}"), format!("Link #EXP-1584\n\n{BRIEF}")];
    let bodies = |messages: &[WorkMessage]| messages.iter().map(|m| m.body.clone().unwrap_or_default()).collect::<Vec<_>>();
    let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
    assert_eq!(bodies(messages), expected);
    let [PickupAction::Deliver { messages, .. }] = live.as_slice() else { panic!("{live:?}") };
    assert_eq!(bodies(messages), expected);
}

/// session-brief.json FORWARDED ISSUES: a message whose issues are still
/// being fetched holds everything that came after it in its session (a
/// message, a card answered later), on a delivery, a wake and a switch
/// alike; what came before it, a card answered before it and other sessions
/// go on.
#[test]
fn a_message_waiting_for_its_issues_holds_what_follows() {
    let row = session("s1", "idle", DEV, "2026-10-01T00:00:00Z");
    let other = session("s2", "idle", DEV, "2026-10-01T00:00:01Z");
    let answered = |id: &str, at: &str| WorkMessage {
        card: Some(serde_json::json!({ "kind": "question", "question": "Which?", "options": ["a", "b"], "answer": "a" })),
        answered_at: Some(at.to_string()),
        author_session_id: Some("s1".to_string()),
        ..card(id, "s1", true)
    };
    let before = message("m1", "s1", "2026-10-02T00:00:01Z");
    let early_answer = answered("c1", "2026-10-02T00:00:01Z");
    let held = WorkMessage { awaits_issues: true, ..message("m2", "s1", "2026-10-02T00:00:02Z") };
    let after = message("m3", "s1", "2026-10-02T00:00:03Z");
    let late_answer = answered("c2", "2026-10-02T00:00:04Z");
    let elsewhere = message("m4", "s2", "2026-10-02T00:00:05Z");
    let all = vec![after.clone(), held.clone(), late_answer.clone(), before.clone(), early_answer, elsewhere];
    let ids = |messages: &[WorkMessage]| messages.iter().map(|m| m.id.clone()).collect::<Vec<_>>();

    // A wake.
    let woke = Pass::new(vec![row.clone(), other.clone()], all.clone()).run();
    let [PickupAction::Resume { messages: first, .. }, PickupAction::Resume { messages: second, .. }] = woke.as_slice() else {
        panic!("{woke:?}")
    };
    assert_eq!((ids(first), ids(second)), (vec!["m1".to_string(), "c1".to_string()], vec!["m4".to_string()]));
    // A live engine.
    let live = Pass::new(vec![row.clone()], all.clone()).live("s1", LiveView::default()).run();
    let [PickupAction::Deliver { messages, .. }, PickupAction::DeliverAnswer { message_id, .. }] = live.as_slice() else {
        panic!("{live:?}")
    };
    assert_eq!((ids(messages), message_id.as_str()), (vec!["m1".to_string()], "c1"));
    // A switch carries what came before, and never starts for the held one.
    let options = Some(LaunchedOptions::of(&row, Some(Vec::new())));
    let moved = WorkItem { effort: Some("high".to_string()), ..row.clone() };
    let view = || LiveView { options: options.clone(), ..LiveView::default() };
    let switch = Pass::new(vec![moved.clone()], vec![before, held.clone(), after.clone()]).live("s1", view()).run();
    let [PickupAction::Switch { messages, .. }] = switch.as_slice() else { panic!("{switch:?}") };
    assert_eq!(ids(messages), ["m1"]);
    assert!(Pass::new(vec![moved], vec![held.clone(), after.clone()]).live("s1", view()).run().is_empty());
    // Nothing before it: nothing starts, a revive or a continuation neither.
    assert!(Pass::new(vec![row], vec![held.clone(), after.clone()]).run().is_empty());
    let root = agent("s1", SESSION_STATUS_IDLE);
    assert!(Pass::new(vec![root.clone()], vec![held.clone(), after.clone()]).run().is_empty());
    // Its issues are here: everything goes, in order, the issues with it.
    let ready = WorkMessage { awaits_issues: false, issue_brief: Some("## Issues\n\n- EXP-1 A".to_string()), ..held };
    let actions = Pass::new(vec![root], vec![after, ready]).run();
    let [PickupAction::Resume { messages, .. }] = actions.as_slice() else { panic!("{actions:?}") };
    assert_eq!(ids(messages), ["m2", "m3"]);
    assert_eq!(messages[0].body.as_deref(), Some("body of m2\n\n## Issues\n\n- EXP-1 A"));
}

/// #ARC-66: a message spoken on an ARC (`via: arc`) reaches the agent with
/// the ARC skill after its words, sealed or plaintext, on a wake and a live
/// delivery alike; an unmarked one is unchanged.
#[test]
fn a_spoken_turn_carries_the_arc_skill() {
    use crate::sealing::{self, test_support};
    let _serial = test_support::serial();
    let fake = test_support::install_fake();
    let row = WorkItem { root_id: Some("sa".to_string()), ..session("sa", "idle", DEV, "2026-10-01T00:00:00Z") };
    fake.keyring.note_sessions(std::slice::from_ref(&row));
    let spoken = WorkMessage {
        body: Some(sealing::seal_body("sa", "What's next today?").unwrap()),
        via: Some("arc".to_string()),
        ..message("am1", "sa", "2026-10-02T00:00:01Z")
    };
    let typed = WorkMessage { body: Some("And tomorrow?".to_string()), ..message("am2", "sa", "2026-10-02T00:00:02Z") };
    let rows = vec![spoken, typed];
    let woke = Pass::new(vec![row.clone()], rows.clone()).run();
    let live = Pass::new(vec![row], rows).live("sa", LiveView::default()).run();
    sealing::uninstall();
    let expected = vec![domain::arc_skill::with_arc_skill("What's next today?", Some("arc")), "And tomorrow?".to_string()];
    assert!(expected[0].starts_with("What's next today?\n\n[arc] ") && expected[0].contains("exponential_show"));
    let bodies = |messages: &[WorkMessage]| messages.iter().map(|m| m.body.clone().unwrap_or_default()).collect::<Vec<_>>();
    let [PickupAction::Resume { messages, .. }] = woke.as_slice() else { panic!("{woke:?}") };
    assert_eq!(bodies(messages), expected);
    let [PickupAction::Deliver { messages, .. }] = live.as_slice() else { panic!("{live:?}") };
    assert_eq!(bodies(messages), expected);
}

/// FEED-180 (`fixtures/session-brief.json`): a sealed first message's
/// `sealedAttachments` follow its opened text into the Request.
#[test]
fn sealed_request_carries_its_attachments() {
    let line = "![shot.png](/api/attachments/11111111-2222-3333-4444-555555555555)".to_string();
    let file = "[run.log](/api/attachments/66666666-7777-8888-9999-000000000000)".to_string();
    let request = request_with_attachments("Match [Image #1] ", &[line.clone(), file.clone()]);
    assert_eq!(request, format!("Match [Image #1]\n\n{line}\n\n{file}"));
    assert_eq!(
        brief_with_request(BRIEF_EMPTY, &request),
        format!("## Request\n\nMatch [Image #1]\n\n{line}\n\n{file}")
    );
    assert_eq!(request_with_attachments("", &[line.clone()]), line);
    assert_eq!(request_with_attachments("words", &[]), "words");
    let wire: runner_core::work::SessionBrief =
        serde_json::from_value(serde_json::json!({"brief": "", "sealedAttachments": [line]})).unwrap();
    assert_eq!(wire.sealed_attachments.len(), 1);
}

/// EXP-1458: an engine card answered in the card reaches the engine
/// opened; a device write-back of a sealed card re-seals the FULL card
/// with the answer; a brief's sealed body opens (locked when it can't).
#[test]
fn sealed_cards_answer_opened_and_write_back_sealed() {
    use crate::sealing::{self, test_support};
    let _serial = test_support::serial();
    let fake = test_support::install_fake();
    let row = WorkItem { root_id: Some("sa".to_string()), ..session("sa", "running", DEV, "2026-10-01T00:00:00Z") };
    fake.keyring.note_sessions(std::slice::from_ref(&row));
    let full = serde_json::json!({"kind": "question", "question": "Which?", "options": ["a", "b"], "questionId": "q-1"});
    let answered = serde_json::json!({
        "kind": "question", "question": "Which?", "options": ["a", "b"], "questionId": "q-1", "answer": "a",
    });
    let card_row = WorkMessage { card: Some(sealing::seal_card_for_session("sa", &answered).unwrap()), ..card("sq", "sa", true) };
    let view = LiveView { open_cards: HashMap::from([("sq".to_string(), "q-1".to_string())]), ..LiveView::default() };
    let actions = Pass::new(vec![row], vec![card_row]).live("sa", view).run();

    remember_sealed_card("sw", "sa", &full);
    let input = runner_core::work::AnswerInput { message_id: "sw".into(), answer: Some(" b ".into()), ..Default::default() };
    let written = sealed_answer(&input).expect("written back");
    let reopened = written.as_ref().map(|card| sealing::open_card("sa", card).card);
    let plain_input = runner_core::work::AnswerInput { message_id: "unknown".into(), ..input.clone() };
    let unknown = sealed_answer(&plain_input).expect("written back");

    let envelope = sealing::seal_body("sa", "Speed it up").unwrap();
    let foreign = sealing::generate_tree_key();
    let other = enet_core::sealed::seal_body(&foreign.public, 1, "x").unwrap();
    let brief = open_embedded_bodies("sa", &format!("## Request\n\n{envelope}\n\n## Note\n\n({other})"));
    sealing::uninstall();

    let [PickupAction::Answer { question_id, card, .. }] = actions.as_slice() else { panic!("{actions:?}") };
    assert_eq!(question_id, "q-1");
    assert_eq!(card["answer"], "a");
    assert_eq!(card["question"], "Which?");

    let written = written.expect("a sealed write-back");
    assert!(written.get("answer").is_none() && written["sealed"].is_string(), "{written}");
    assert_eq!(written["answered"], true);
    let reopened = reopened.unwrap();
    assert_eq!(reopened["answer"], "b");
    assert_eq!(reopened["answers"], serde_json::json!(["b"]));
    assert_eq!(reopened["questionId"], "q-1");
    assert_eq!(unknown, None, "a card this process never saw goes plaintext");
    assert_eq!(brief, format!("## Request\n\nSpeed it up\n\n## Note\n\n({})", sealing::LOCKED_TEXT));
}

/// #EXP-1584: a forwarded issue's section follows the body the agent
/// reads, exactly as `withIssueBrief` (fixtures `deliveryCases`).
#[test]
fn issue_brief_delivery_replays_the_fixture() {
    let fx: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../../packages/domain-contract/fixtures/session-brief.json")).unwrap();
    let cases = fx["deliveryCases"].as_array().unwrap();
    assert!(cases.len() >= 4);
    for case in cases {
        assert_eq!(
            with_issue_brief(case["body"].as_str().unwrap(), case["issueBrief"].as_str()),
            case["expected"].as_str().unwrap(),
            "{}",
            case["name"]
        );
    }
}

/// FEED-178: a sealed first message's opened text goes in as the
/// Request exactly as the server's `composeBrief` puts a plaintext one:
/// every fixture case with text, recomposed from the case WITHOUT it.
#[test]
fn sealed_request_composes_like_the_server() {
    let fx: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../../packages/domain-contract/fixtures/session-brief.json")).unwrap();
    assert_eq!(fx["headings"]["request"], BRIEF_REQUEST_HEADING);
    assert_eq!(fx["empty"], BRIEF_EMPTY);
    let without_request = |expected: &str| -> String {
        let rest = expected.split_once("\n\n## ").map(|(_, rest)| format!("## {rest}"));
        rest.unwrap_or_else(|| BRIEF_EMPTY.to_string())
    };
    let mut checked = 0;
    for case in fx["cases"].as_array().unwrap() {
        let (Some(text), Some(expected)) = (case["input"]["text"].as_str(), case["expected"].as_str()) else { continue };
        if text.trim().is_empty() || !expected.starts_with("## Request") || expected.ends_with('…') {
            continue;
        }
        assert_eq!(brief_with_request(&without_request(expected), text), expected, "{}", case["name"]);
        checked += 1;
    }
    assert!(checked >= 3, "{checked}");
    assert_eq!(brief_with_request("## Issues\n\n- A-1 x", "  "), "## Issues\n\n- A-1 x");
    let long = format!("{}\nend", "a".repeat(domain::contract::SESSIONS_SEND_BRIEF_MAX_BYTES));
    assert_eq!(brief_with_request(BRIEF_EMPTY, &long), "## Request\n\n…");
}

/// FEED-178: a launch's sealed request opens once its key arrives; one
/// that never does reads LOCKED_TEXT instead of vanishing.
#[test]
fn sealed_request_waits_for_its_key() {
    use crate::sealing::{self, test_support};
    let _serial = test_support::serial();
    let fake = test_support::install_fake();
    let row = WorkItem { root_id: Some("sk".to_string()), ..session("sk", "running", DEV, "2026-10-01T00:00:00Z") };
    fake.keyring.note_sessions(std::slice::from_ref(&row));
    let envelope = sealing::seal_body("sk", "Align the sidebar").unwrap();
    let foreign = sealing::generate_tree_key();
    // An epoch this install holds no secret for (yet).
    let other = enet_core::sealed::seal_body(&foreign.public, 2, "x").unwrap();
    let step = std::time::Duration::from_millis(5);
    let opened = sealing::open_body_text_waiting("sk", &envelope, std::time::Duration::from_secs(1), step);
    let started = std::time::Instant::now();
    let locked = sealing::open_body_text_waiting("sk", &other, std::time::Duration::from_millis(50), step);
    sealing::uninstall();
    assert_eq!(opened.as_deref(), Some("Align the sidebar"));
    assert_eq!(locked, None);
    assert!(started.elapsed() >= std::time::Duration::from_millis(50), "a missing key is waited for");
}

#[test]
fn answered_card_mirrors_the_servers_merge() {
    let plan = serde_json::json!({"kind": "plan", "pages": [{"text": "Do it"}, {"question": {"id": "q", "prompt": "Q?", "options": []}}]});
    let input = runner_core::work::AnswerInput {
        message_id: "m".into(),
        decision: Some("approved".into()),
        fresh: Some(true),
        feedback: Some("  ".into()),
        answers: Some(serde_json::json!({"q": [" A ", ""], "r": []})),
        ..Default::default()
    };
    let merged = answered_card(&plan, &input).unwrap();
    assert_eq!(merged["decision"], "approved");
    assert_eq!(merged["fresh"], true);
    assert!(merged["feedback"].is_null());
    assert_eq!(merged["answers"], serde_json::json!({"q": ["A"]}));
    let question = serde_json::json!({"kind": "question", "question": "Which?"});
    let picks = runner_core::work::AnswerInput { answers: Some(serde_json::json!(["a", "b"])), ..Default::default() };
    let merged = answered_card(&question, &picks).unwrap();
    assert_eq!(merged["answers"], serde_json::json!(["a", "b"]));
    assert!(merged["answer"].as_str().is_some_and(|a| a.contains('a') && a.contains('b')));
    assert_eq!(answered_card(&question, &runner_core::work::AnswerInput::default()), None);
    assert_eq!(answered_card(&serde_json::json!({"kind": "report"}), &input), None);
}

#[test]
fn pending_input_is_a_persons_message_or_another_sessions() {
    assert!(is_pending_input(&message("m1", "s1", "t")));
    assert!(!is_pending_input(&consumed(message("m1", "s1", "t"))));
    assert!(is_pending_input(&report("r1", "s1", "c1", "Done.")));
    assert!(!is_pending_input(&consumed(report("r1", "s1", "c1", "Done."))));
    // The session's own reply and its cards never wait.
    let reply = WorkMessage { author_kind: Some("agent".to_string()), ..message("a1", "s1", "t") };
    assert!(!is_pending_input(&reply));
    assert!(!is_pending_input(&card("q1", "s1", false)));
    let own = WorkMessage { author_session_id: Some("s1".to_string()), ..reply.clone() };
    assert!(!is_pending_input(&own));
}

/// #EXP-2069 (`chat-express.json` `inputCases`): a person's message
/// carrying an `action` card reaches the agent as its `[action]` line,
/// then the body, byte for byte.
#[test]
fn an_action_card_reads_as_its_action_input() {
    let fixture = domain::chat_express::fixture();
    let cases = fixture["inputCases"].as_array().expect("inputCases");
    assert!(!cases.is_empty());
    for case in cases {
        let row = WorkMessage {
            body: Some(case["body"].as_str().unwrap().to_string()),
            card: Some(case["card"].clone()),
            ..message("m9", "s1", "2026-10-02T00:00:00Z")
        };
        assert!(is_pending_input(&row), "{}", case["name"]);
        assert_eq!(input_text(&row, &[], &MemberInputs::default()), case["expected"].as_str().unwrap(), "{}", case["name"]);
    }
    // A card that is not an action reads as before.
    let plain = WorkMessage { card: Some(serde_json::json!({"kind": "note"})), ..message("m8", "s1", "t") };
    assert_eq!(input_text(&plain, &[], &MemberInputs::default()), "body of m8");
}

#[test]
fn a_report_reads_as_the_childs_summary_with_its_id() {
    let child = WorkItem { title: Some("Fix the cart".to_string()), ..session("c1", "ended", DEV, "t") };
    let sessions = vec![child];
    assert_eq!(
        input_text(&report("r1", "s1", "c1", "Opened PR #12."), &sessions, &MemberInputs::default()),
        "Report from Fix the cart (session c1, ended): Opened PR #12."
    );
    // An unsynced (or untitled) child is a Session; no summary = the body.
    let mut bare = report("r2", "s1", "c9", "");
    bare.body = Some("Ended without a summary.".to_string());
    assert_eq!(
        input_text(&bare, &sessions, &MemberInputs::default()),
        "Report from Session (session c9, ended): Ended without a summary."
    );
    let asked = WorkMessage {
        card: None,
        body: Some("Which branch?".to_string()),
        ..report("q2", "s1", "c1", "")
    };
    assert_eq!(input_text(&asked, &sessions, &MemberInputs::default()), "Message from Fix the cart (session c1): Which branch?");
    assert_eq!(input_text(&message("m1", "s1", "t"), &sessions, &MemberInputs::default()), "body of m1");
}

#[test]
fn a_system_input_is_led_by_its_marker_tag() {
    // #EXP-1772 (transcript-grouping.json feedInput): an `event` card's
    // input reads `[<key>] ` + exactly today's text.
    let event = |card: serde_json::Value, body: &str| WorkMessage {
        body: Some(body.to_string()),
        card: Some(card),
        ..message("e1", "s1", "2026-10-02T00:00:01Z")
    };
    let fired = event(
        serde_json::json!({"kind": "event", "event": "trigger_fired", "triggerId": "t1", "name": null}),
        "Schedule `*/30 * * * *` fired.",
    );
    assert_eq!(input_text(&fired, &[], &MemberInputs::default()), "[schedule] Schedule `*/30 * * * *` fired.");
    let blank = event(serde_json::json!({"kind": "event", "event": "trigger_fired", "name": "  "}), "x");
    assert_eq!(input_tag(&blank), Some("schedule"));
    let named = event(serde_json::json!({"kind": "event", "event": "trigger_fired", "name": "pr.merged"}), "x");
    assert_eq!(input_tag(&named), Some("event"));
    for key in ["pr_opened", "pr_merged", "pr_merge", "pr_checks"] {
        let line = event(serde_json::json!({"kind": "event", "event": key}), "x");
        assert_eq!(input_tag(&line), Some(key));
    }
    let other = event(serde_json::json!({"kind": "event", "event": "issue_linked"}), "x");
    assert_eq!(input_text(&other, &[], &MemberInputs::default()), "[event] x");
    // A session status line keeps its `Message from …` lead after the tag.
    let child = WorkItem { title: Some("Fix the cart".to_string()), ..session("c1", "running", DEV, "t") };
    let status = WorkMessage {
        author_kind: Some("system".to_string()),
        author_session_id: Some("c1".to_string()),
        body: Some("Started working on its device.".to_string()),
        card: Some(serde_json::json!({"kind": "event", "event": "session_started", "sessionId": "c1"})),
        ..message("e2", "s1", "2026-10-02T00:00:02Z")
    };
    assert_eq!(
        input_text(&status, &[child], &MemberInputs::default()),
        "[session] Message from Fix the cart (session c1): Started working on its device."
    );
    let tagged = domain::transcript_grouping::feed_input(&input_text(&fired, &[], &MemberInputs::default()));
    assert!(matches!(tagged, Some(domain::transcript_grouping::FeedInput::Marker { ref key, .. }) if key == "schedule"));
    // Everything else is untouched.
    assert_eq!(input_tag(&message("m1", "s1", "t")), None);
    assert_eq!(input_tag(&report("r1", "s1", "c1", "Done.")), None);
    assert_eq!(input_text(&message("m1", "s1", "t"), &[], &MemberInputs::default()), "body of m1");
}

/// #EXP-1990 (transcript-grouping.json MEMBER INPUTS): in a team agent's
/// group chat a person's plain message names its author; every other
/// session and every other input stays byte-identical.
#[test]
fn a_group_chats_person_line_names_its_member() {
    use domain::transcript_grouping::{feed_input, FeedInput};
    let agent = |id: &str, group: Option<&str>| -> domain::rows::AgentDefRow {
        serde_json::from_value(serde_json::json!({"id": id, "group_chat_id": group})).expect("an agents row")
    };
    let root = |id: &str, agent: &str| WorkItem { agent_id: Some(agent.to_string()), ..session(id, "idle", DEV, "t") };
    let user = |id: &str, name: Option<&str>| domain::rows::User {
        id: id.to_string(),
        name: name.map(str::to_string),
        email: None,
        image: None,
        created_at: None,
        updated_at: None,
    };
    // g1 = Release's group chat; p1 = a private conversation with an
    // agent that has no group chat; c1 = a child of the group chat.
    let child = WorkItem { parent_id: Some("g1".to_string()), ..root("c1", "a1") };
    let sessions = vec![root("g1", "a1"), root("p1", "a2"), child];
    let agents = vec![agent("a1", Some("g1")), agent("a2", None)];
    let users = vec![user("u-mira", Some("Mira Chen")), user("u-blank", Some("  "))];
    let members = MemberInputs::new(&sessions, &agents, &users);
    let by = |session: &str, author: &str, body: &str| WorkMessage {
        author_id: Some(author.to_string()),
        body: Some(body.to_string()),
        ..message("m1", session, "2026-10-02T00:00:00Z")
    };
    let line = input_text(&by("g1", "u-mira", "Ship it\n\nnow"), &sessions, &members);
    assert_eq!(line, "Message from Mira Chen (member u-mira): Ship it\n\nnow");
    assert_eq!(
        feed_input(&line),
        Some(FeedInput::Member { name: "Mira Chen".into(), user_id: "u-mira".into(), body: "Ship it\n\nnow".into() })
    );
    // A member whose row is gone (or nameless) reads the fallback name.
    for gone in ["u-gone", "u-blank"] {
        assert_eq!(
            input_text(&by("g1", gone, "hi"), &sessions, &members),
            format!("Message from Former member (member {gone}): hi")
        );
    }
    // The same line in a private conversation, in a child of the group
    // chat, and on a device that syncs no agents = the bare body.
    assert_eq!(input_text(&by("p1", "u-mira", "Ship it"), &sessions, &members), "Ship it");
    assert_eq!(input_text(&by("c1", "u-mira", "Ship it"), &sessions, &members), "Ship it");
    assert_eq!(input_text(&by("g1", "u-mira", "Ship it"), &sessions, &MemberInputs::default()), "Ship it");
    // #FEED-312: a command stays the command the device acts on.
    for command in ["/new", " /new\n", "/compact keep the plan", "/model opus"] {
        let row = by("g1", "u-mira", command);
        let body = input_text(&row, &sessions, &members);
        assert_eq!(body, command);
        assert_eq!(is_new_conversation(&WorkMessage { body: Some(body), ..row }), command.trim() == "/new");
    }
    // A message without an author keeps its body.
    assert_eq!(input_text(&message("m1", "g1", "t"), &sessions, &members), "body of m1");
    // A trigger's event card keeps its tag, an action card its form,
    // another session's message its own lead.
    let fired = WorkMessage {
        card: Some(serde_json::json!({"kind": "event", "event": "trigger_fired", "name": null})),
        ..by("g1", "u-mira", "Schedule `*/30 * * * *` fired.")
    };
    assert_eq!(input_text(&fired, &sessions, &members), "[schedule] Schedule `*/30 * * * *` fired.");
    let case = &domain::chat_express::fixture()["inputCases"][0];
    let pressed = WorkMessage { card: Some(case["card"].clone()), ..by("g1", "u-mira", case["body"].as_str().unwrap()) };
    assert_eq!(input_text(&pressed, &sessions, &members), case["expected"].as_str().unwrap());
    let relayed = WorkMessage {
        author_kind: Some("agent".to_string()),
        author_session_id: Some("c1".to_string()),
        ..by("g1", "u-mira", "Which branch?")
    };
    assert_eq!(
        domain::transcript_grouping::cross_session_input(&input_text(&relayed, &sessions, &members)).map(|input| input.session_id),
        Some("c1".to_string())
    );
    // The plan hands the worded text on; the row it read is untouched.
    let pending = by("g1", "u-mira", "Ship it");
    let live: HashMap<String, LiveView> = HashMap::from([("g1".to_string(), LiveView::default())]);
    let rows = vec![WorkItem { status: Some("idle".to_string()), ..root("g1", "a1") }];
    let actions = plan(PickupInput {
        device_id: DEV,
        sessions: &rows,
        messages: std::slice::from_ref(&pending),
        live: &live,
        in_flight: &HashSet::new(),
        revive_held: &HashSet::new(),
        wall_due: &HashSet::new(),
        moves: &[],
        member_inputs: &MemberInputs::new(&rows, &agents, &users),
        sessions_complete: true,
    });
    let delivered: Vec<&str> = actions
        .iter()
        .flat_map(|action| match action {
            PickupAction::Deliver { messages, .. } => messages.iter().filter_map(|m| m.body.as_deref()).collect(),
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(delivered, ["Message from Mira Chen (member u-mira): Ship it"]);
    assert_eq!(pending.body.as_deref(), Some("Ship it"));
    // #EXP-2119: a card's answer reads as the member who answered it;
    // a session's answer, and any answer outside a group chat, as before.
    let answer = |root: &str, by: Option<&str>| {
        let mut card = serde_json::json!({"kind": "question", "question": "Which?", "options": ["a"], "answers": ["a"]});
        if let Some(by) = by {
            card["answeredBy"] = serde_json::json!(by);
        }
        tool_card("q1", root, card)
    };
    assert_eq!(
        answered_card_input(&answer("g1", Some("u-mira")), &members),
        "Message from Mira Chen (member u-mira): Answer to \"Which?\": a"
    );
    assert_eq!(answered_card_input(&answer("g1", None), &members), "Answer to \"Which?\": a");
    assert_eq!(answered_card_input(&answer("c1", Some("u-mira")), &members), "Answer to \"Which?\": a");
    let card = answer("g1", Some("u-mira"));
    let actions = plan(PickupInput {
        device_id: DEV,
        sessions: &rows,
        messages: std::slice::from_ref(&card),
        live: &live,
        in_flight: &HashSet::new(),
        revive_held: &HashSet::new(),
        wall_due: &HashSet::new(),
        moves: &[],
        member_inputs: &MemberInputs::new(&rows, &agents, &users),
        sessions_complete: true,
    });
    assert!(
        matches!(actions.as_slice(), [PickupAction::DeliverAnswer { text, .. }] if text == "Message from Mira Chen (member u-mira): Answer to \"Which?\": a"),
        "{actions:?}"
    );
}

#[test]
fn a_private_report_reads_with_its_hint_never_the_bare_lead() {
    // #FEED-158 (packages/eagent incidents.json): the starter got only
    // "A private chat finished." and took the run for empty.
    let child = WorkItem { title: Some("MA-1418".to_string()), ..session("d02b2da4", "ended", DEV, "t") };
    let mut hidden = report("r1", "s1", "d02b2da4", "A private chat finished.");
    hidden.body = Some(
        "A private chat finished.\nRead it with exponential_sessions({op: \"get\", id: \"d02b2da4\"}) if your account may see it."
            .to_string(),
    );
    assert_eq!(
        input_text(&hidden, &[child], &MemberInputs::default()),
        "Report from MA-1418 (session d02b2da4, ended): A private chat finished.\nRead it with exponential_sessions({op: \"get\", id: \"d02b2da4\"}) if your account may see it."
    );
}

#[test]
fn a_report_wakes_an_idle_parent_and_reaches_a_live_one_like_a_message() {
    let parent = session("s1", "idle", DEV, "2026-10-01T00:00:00Z");
    let child = WorkItem {
        parent_id: Some("s1".to_string()),
        title: Some("Fix the cart".to_string()),
        ..session("c1", "ended", DEV, "2026-10-01T00:00:01Z")
    };
    let rows = vec![report("r1", "s1", "c1", "Opened PR #12.")];
    let expected = WorkMessage {
        body: Some("Report from Fix the cart (session c1, ended): Opened PR #12.".to_string()),
        ..rows[0].clone()
    };
    assert_eq!(
        Pass::new(vec![parent.clone(), child.clone()], rows.clone()).run(),
        vec![PickupAction::Resume { session: parent.clone(), messages: vec![expected.clone()] }]
    );
    let running = session("s1", "running", DEV, "2026-10-01T00:00:00Z");
    assert_eq!(
        Pass::new(vec![running, child.clone()], rows.clone()).live("s1", LiveView::default()).run(),
        vec![PickupAction::Deliver { session_id: "s1".to_string(), messages: vec![expected] }]
    );
    // Consumed = delivered: nothing more.
    let done = vec![consumed(rows[0].clone())];
    assert_eq!(Pass::new(vec![parent, child], done).run(), vec![]);
}

#[test]
fn a_queued_row_on_this_device_launches_and_nothing_else_does() {
    let mine = session("s1", "queued", DEV, "2026-10-01T00:00:00Z");
    let pass = Pass::new(
        vec![
            mine.clone(),
            session("s2", "queued", "dev-2", "2026-10-01T00:00:00Z"),
            session("s3", "ended", DEV, "2026-10-01T00:00:00Z"),
            session("s4", "running", DEV, "2026-10-01T00:00:00Z"),
            session("s5", "idle", DEV, "2026-10-01T00:00:00Z"),
        ],
        vec![],
    );
    assert_eq!(pass.run(), vec![PickupAction::Launch { session: mine }]);
}

#[test]
fn in_flight_and_live_rows_are_not_launched_again() {
    let mut pass = Pass::new(
        vec![
            session("s1", "queued", DEV, "2026-10-01T00:00:00Z"),
            session("s2", "queued", DEV, "2026-10-01T00:00:00Z"),
        ],
        vec![message("m1", "s1", "2026-10-02T00:00:00Z")],
    )
    .live("s2", LiveView::default());
    pass.in_flight.insert("s1".to_string());
    assert_eq!(pass.run(), vec![]);
}

#[test]
fn a_queued_agent_launches() {
    let row = agent("a1", "queued");
    assert_eq!(
        Pass::new(vec![row.clone()], vec![]).run(),
        vec![PickupAction::Launch { session: row }]
    );
}

#[test]
fn an_engineless_running_or_idle_row_with_a_pending_message_resumes_on_the_oldest() {
    let chat = session("s1", "idle", DEV, "2026-10-01T00:00:00Z");
    let restarted = session("s2", "running", DEV, "2026-10-01T00:00:01Z");
    let sleeping = agent("a1", "idle");
    let pass = Pass::new(
        vec![
            chat.clone(),
            restarted.clone(),
            sleeping.clone(),
            session("s3", "idle", DEV, "2026-10-01T00:00:02Z"),
            session("s4", "ended", DEV, "2026-10-01T00:00:03Z"),
            session("s5", "idle", "dev-2", "2026-10-01T00:00:04Z"),
        ],
        vec![
            message("m2", "s1", "2026-10-02T00:00:02Z"),
            message("m1", "s1", "2026-10-02T00:00:01Z"),
            message("m3", "s2", "2026-10-02T00:00:00Z"),
            message("m4", "a1", "2026-10-02T00:00:00Z"),
            consumed(message("m5", "s3", "2026-10-02T00:00:00Z")),
            message("m6", "s4", "2026-10-02T00:00:00Z"),
            message("m7", "s5", "2026-10-02T00:00:00Z"),
        ],
    );
    assert_eq!(
        pass.run(),
        vec![
            PickupAction::Resume {
                session: sleeping,
                messages: vec![message("m4", "a1", "2026-10-02T00:00:00Z")],
            },
            // FEED-129: every pending message, oldest first.
            PickupAction::Resume {
                session: chat,
                messages: vec![
                    message("m1", "s1", "2026-10-02T00:00:01Z"),
                    message("m2", "s1", "2026-10-02T00:00:02Z"),
                ],
            },
            PickupAction::Resume {
                session: restarted,
                messages: vec![message("m3", "s2", "2026-10-02T00:00:00Z")],
            },
        ]
    );
}

#[test]
fn ended_and_gone_live_sessions_are_killed_and_get_nothing_else() {
    let pass = Pass::new(
        vec![session("s1", "ended", DEV, "2026-10-01T00:00:00Z")],
        vec![message("m1", "s1", "2026-10-02T00:00:00Z")],
    )
    .live("s1", handed(&["gone"]))
    .live("s2", LiveView::default());
    assert_eq!(
        pass.run(),
        vec![
            PickupAction::Kill { session_id: "s1".to_string() },
            PickupAction::Kill { session_id: "s2".to_string() },
        ]
    );
}

/// #FEED-359: mid-refetch the `sessions` shape holds only the pages that
/// came: a live engine whose row is MISSING then is no kill (its end report
/// ended working children for real); a row that reads ended still is.
#[test]
fn a_missing_row_is_no_kill_until_the_sessions_shape_is_caught_up() {
    let mut pass = Pass::new(vec![session("s1", "ended", DEV, "2026-10-01T00:00:00Z")], vec![])
        .live("s1", LiveView::default())
        .live("s2", LiveView::default());
    pass.sessions_complete = false;
    assert_eq!(pass.run(), vec![PickupAction::Kill { session_id: "s1".to_string() }]);
    pass.sessions_complete = true;
    assert_eq!(
        pass.run(),
        vec![
            PickupAction::Kill { session_id: "s1".to_string() },
            PickupAction::Kill { session_id: "s2".to_string() },
        ]
    );
}

/// EXP-1542 (#FEED-169, review): the SERVER's record decides who hands
/// off: a move FROM this device not handed off yet = a HandOff (live:
/// after its kill; else from the run record, a revived root now naming
/// another device included); a move TO this device, a handed-off one
/// and a plain end never do. Before the record syncs, a live row's
/// moved line written with its end still counts; an OLD moved line (a
/// session that moved here and ended later) never does.
#[test]
fn only_a_recorded_move_from_this_device_hands_its_branch_off() {
    let ended = |id: &str, device: &str| WorkItem {
        branch: Some(format!("exp/session-{id}")),
        ended_at: Some("2026-10-02T00:00:01Z".to_string()),
        ..session(id, "ended", device, "2026-10-01T00:00:00Z")
    };
    let moved_line = |id: &str, session: &str, at: &str| WorkMessage {
        author_kind: Some("system".to_string()),
        body: Some("Moved from Laptop to DESKTOP-2K0CVDE".to_string()),
        consumed_at: Some(at.to_string()),
        ..message(id, session, at)
    };
    let record = |id: &str, session: &str, from: &str, handed_off: bool| MoveRecord {
        id: id.to_string(),
        session_id: session.to_string(),
        from_device_id: from.to_string(),
        handed_off,
    };
    let pass = Pass::new(
        vec![ended("s1", DEV), ended("s2", DEV), ended("s3", DEV), ended("s4", DEV), ended("s5", "dev-b"), ended("s6", DEV)],
        vec![moved_line("m3", "s3", "2026-10-01T00:00:05Z")],
    )
    .live("s1", LiveView::default())
    .moves(vec![
        record("mv-1", "s1", DEV, false),
        record("mv-2", "s2", DEV, false),
        // s3 moved HERE once and ended here later: no record from here.
        record("mv-3", "s3", "dev-b", false),
        record("mv-4", "s4", DEV, true),
        // A revived root: the row names the new device now.
        record("mv-5", "s5", DEV, false),
    ]);
    assert_eq!(
        pass.run(),
        vec![
            PickupAction::Kill { session_id: "s1".to_string() },
            PickupAction::HandOff { session_id: "s1".to_string(), live: true, move_id: Some("mv-1".to_string()) },
            PickupAction::HandOff { session_id: "s2".to_string(), live: false, move_id: Some("mv-2".to_string()) },
            PickupAction::HandOff { session_id: "s5".to_string(), live: false, move_id: Some("mv-5".to_string()) },
        ]
    );
    // A live relocation read before its record synced: the line written
    // with its end counts; an old line, or one on a row naming another
    // device, does not.
    let fresh = Pass::new(vec![ended("s6", DEV)], vec![moved_line("m6", "s6", "2026-10-02T00:00:01Z")])
        .live("s6", LiveView::default());
    assert_eq!(
        fresh.run(),
        vec![
            PickupAction::Kill { session_id: "s6".to_string() },
            PickupAction::HandOff { session_id: "s6".to_string(), live: true, move_id: None },
        ]
    );
    let old = Pass::new(vec![ended("s3", DEV)], vec![moved_line("m3", "s3", "2026-10-01T00:00:05Z")])
        .live("s3", LiveView::default());
    assert_eq!(old.run(), vec![PickupAction::Kill { session_id: "s3".to_string() }]);
    // A person's text that reads the same is no moved line.
    let person = WorkMessage { body: Some("Moved from here".to_string()), ..message("m7", "s6", "2026-10-02T00:00:01Z") };
    assert!(!relocated_just_now(&ended("s6", DEV), &[&person], DEV));
}

/// EXP-1542 (review): a no-engine hand-off with no run record reports
/// `none` at once (the continuation stops waiting); a run another live
/// process here holds (a foreground `code`/`run`) WAITS for it to exit
/// (the daemon retries, never gives up); its own or a dead pid runs.
#[test]
fn a_hand_off_waits_for_a_live_foreground_host_and_runs_once_it_is_gone() {
    assert_eq!(hand_off_step(None, 10, |_| true), HandOffStep::Nothing);
    let dir = temp_dir("pickup-hand-off-step");
    let record = |pid: Option<u32>| RunRecord {
        clone: Some(std::path::PathBuf::from("/tmp/clone")),
        branch: Some("exp/session-s1".to_string()),
        base_branch: Some("main".to_string()),
        host_pid: pid,
        ..record(&dir.0, "s1")
    };
    assert_eq!(hand_off_step(Some(record(Some(77))), 10, |pid| pid == 77), HandOffStep::Wait);
    assert!(matches!(hand_off_step(Some(record(Some(77))), 10, |_| false), HandOffStep::Run(_)));
    assert!(matches!(hand_off_step(Some(record(Some(10))), 10, |_| true), HandOffStep::Run(_)));
    let repo_less = RunRecord { clone: None, ..record(None) };
    assert_eq!(hand_off_step(Some(repo_less), 10, |_| true), HandOffStep::Nothing);
}

#[test]
fn a_handed_message_whose_row_is_gone_is_revoked_a_consumed_one_is_not() {
    let pass = Pass::new(
        vec![session("s1", "running", DEV, "2026-10-01T00:00:00Z")],
        vec![consumed(message("m1", "s1", "2026-10-02T00:00:01Z"))],
    )
    .live("s1", handed(&["m1", "m2"]));
    assert_eq!(
        pass.run(),
        vec![PickupAction::Revoke { session_id: "s1".to_string(), message_id: "m2".to_string() }]
    );
}

/// #FEED-229: a stranded handed message (an idle engine never read it,
/// its row still pending) is revoked and delivered again; a handed one
/// that is merely in flight is left alone.
#[test]
fn a_stranded_handed_message_is_revoked_and_delivered_again() {
    let row = message("m1", "s1", "2026-10-02T00:00:01Z");
    let pass = Pass::new(
        vec![session("s1", "running", DEV, "2026-10-01T00:00:00Z")],
        vec![row.clone(), message("m2", "s1", "2026-10-02T00:00:02Z")],
    )
    .live(
        "s1",
        LiveView { stranded: HashSet::from(["m1".to_string()]), ..handed(&["m1", "m2"]) },
    );
    assert_eq!(
        pass.run(),
        vec![
            PickupAction::Revoke { session_id: "s1".to_string(), message_id: "m1".to_string() },
            PickupAction::Deliver { session_id: "s1".to_string(), messages: vec![row] },
        ]
    );
}

/// EXP-1316: a relay answer finds the card posted for its question,
/// once; another session's or an unknown question finds none.
#[test]
fn a_relay_answer_maps_onto_its_card_once() {
    let cards = HashMap::from([
        ("c1".to_string(), "q-1".to_string()),
        ("c2".to_string(), "q-2".to_string()),
    ]);
    assert_eq!(card_message_for(&cards, "q-2").as_deref(), Some("c2"));
    assert_eq!(card_message_for(&cards, "q-9"), None);

    let engine = Arc::new(FakeEngine::default());
    engine.cards.lock().unwrap().extend(cards);
    let live = LiveRegistry::default();
    live.insert("s1", engine, None);
    let input = live
        .resolve_card_input("s1", "q-1", None, Some("rejected".into()), None, Some("Smaller".into()))
        .expect("the card");
    assert_eq!(
        input,
        runner_core::work::AnswerInput {
            message_id: "c1".into(),
            answer: None,
            decision: Some("rejected".into()),
            fresh: None,
            feedback: Some("Smaller".into()),
            ..Default::default()
        }
    );
    assert!(live.resolve_card_input("s1", "q-1", Some("a".into()), None, None, None).is_none(), "once");
    assert!(live.resolve_card_input("s2", "q-2", Some("a".into()), None, None, None).is_none());
    assert!(!live.live_views()["s1"].open_cards.contains_key("c1"), "never re-fed");
}

#[test]
fn only_answered_open_cards_are_answered() {
    let answered = card("c1", "s1", true);
    let view = LiveView {
        open_cards: HashMap::from([
            ("c1".to_string(), "q-1".to_string()),
            ("c2".to_string(), "q-2".to_string()),
            ("c-gone".to_string(), "q-3".to_string()),
        ]),
        ..LiveView::default()
    };
    let pass = Pass::new(
        vec![session("s1", "running", DEV, "2026-10-01T00:00:00Z")],
        // c2 is still open; c3 is answered but not one of ours.
        vec![answered.clone(), card("c2", "s1", false), card("c3", "s1", true)],
    )
    .live("s1", view);
    assert_eq!(
        pass.run(),
        vec![PickupAction::Answer {
            session_id: "s1".to_string(),
            message_id: "c1".to_string(),
            question_id: "q-1".to_string(),
            card: answered.card.unwrap(),
        }]
    );
}

#[test]
fn a_pass_orders_kills_starts_revokes_deliveries_answers() {
    let late = session("q2", "queued", DEV, "2026-10-01T00:00:09Z");
    let early = session("q1", "queued", DEV, "2026-10-01T00:00:01Z");
    let idle = session("i1", "idle", DEV, "2026-10-01T00:00:05Z");
    let answered = card("c1", "l1", true);
    let pass = Pass::new(
        vec![
            late.clone(),
            session("l1", "running", DEV, "2026-10-01T00:00:00Z"),
            session("l2", "running", DEV, "2026-10-01T00:00:00Z"),
            idle.clone(),
            early.clone(),
        ],
        vec![
            message("m-l2", "l2", "2026-10-02T00:00:01Z"),
            message("m-l1", "l1", "2026-10-02T00:00:02Z"),
            message("m-i1", "i1", "2026-10-02T00:00:00Z"),
            answered.clone(),
        ],
    )
    .live(
        "l1",
        LiveView {
            handed: HashSet::from(["revoked".to_string()]),
            open_cards: HashMap::from([("c1".to_string(), "q-1".to_string())]),
            row_account: None,
            running_account: None,
            options: None,
            agent_model: None,
            stranded: HashSet::new(),
            ending: false,
        },
    )
    .live("l2", LiveView::default())
    .live("dead", LiveView::default());
    assert_eq!(
        pass.run(),
        vec![
            PickupAction::Kill { session_id: "dead".to_string() },
            PickupAction::Launch { session: early },
            PickupAction::Resume {
                session: idle,
                messages: vec![message("m-i1", "i1", "2026-10-02T00:00:00Z")],
            },
            PickupAction::Launch { session: late },
            PickupAction::Revoke { session_id: "l1".to_string(), message_id: "revoked".to_string() },
            PickupAction::Deliver {
                session_id: "l2".to_string(),
                messages: vec![message("m-l2", "l2", "2026-10-02T00:00:01Z")],
            },
            PickupAction::Deliver {
                session_id: "l1".to_string(),
                messages: vec![message("m-l1", "l1", "2026-10-02T00:00:02Z")],
            },
            PickupAction::Answer {
                session_id: "l1".to_string(),
                message_id: "c1".to_string(),
                question_id: "q-1".to_string(),
                card: answered.card.unwrap(),
            },
        ]
    );
}

// ---- ClaimLock + LiveRegistry ----

/// EXP-2130, the other process of the tests below: takes a claim, says
/// so, then holds it (`hold`) or re-execs (`exec`, what an update does).
#[cfg(unix)]
#[test]
#[ignore = "a helper process of the claim tests"]
fn claim_holder_process() {
    let Ok(dir) = std::env::var("EXP_TEST_CLAIM_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    let claim = ClaimLock::try_acquire(&dir, "s-1").unwrap().expect("free");
    std::fs::write(dir.join("held"), "").unwrap();
    if std::env::var("EXP_TEST_CLAIM_EXEC").is_ok() {
        use std::os::unix::process::CommandExt;
        panic!("{}", std::process::Command::new("sleep").arg("120").exec());
    }
    std::thread::sleep(std::time::Duration::from_secs(120));
    drop(claim);
}

#[cfg(unix)]
struct ClaimHolder(std::process::Child);

#[cfg(unix)]
impl ClaimHolder {
    fn start(dir: &std::path::Path, exec: bool) -> Self {
        let _ = std::fs::remove_file(dir.join("held"));
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "pickup::tests::claim_holder_process", "--ignored", "--nocapture"])
            .env("EXP_TEST_CLAIM_DIR", dir)
            .stdout(std::process::Stdio::null());
        if exec {
            command.env("EXP_TEST_CLAIM_EXEC", "1");
        }
        let held = Self(command.spawn().unwrap());
        for _ in 0..600 {
            if dir.join("held").exists() {
                return held;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("the holder never took the claim");
    }

    fn kill(mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

#[cfg(unix)]
impl Drop for ClaimHolder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// EXP-2130: a live process's claim is never taken (also once its
/// heartbeat stalled past `stale`); a killed one's at once, not 30 s later.
#[cfg(unix)]
#[test]
fn a_killed_process_claim_is_taken_at_once_and_a_live_ones_never() {
    let dir = temp_dir("pickup-claim-killed");
    let holder = ClaimHolder::start(&dir.0, false);
    assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_none(), "held by a live process");
    // A stalled host: stopped, its directory an hour old.
    unsafe { libc::kill(holder.0.id() as i32, libc::SIGSTOP) };
    let lock = ClaimLock::path(&dir.0, "s-1").unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::open(&lock).unwrap().set_modified(old).unwrap();
    assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_none(), "stalled is not gone");
    unsafe { libc::kill(holder.0.id() as i32, libc::SIGCONT) };
    holder.kill();

    let holder = ClaimHolder::start(&dir.0, false);
    holder.kill();
    assert!(lock.is_dir(), "killed: nothing was released");
    let claim = ClaimLock::try_acquire(&dir.0, "s-1").unwrap().expect("taken at once");
    assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_none(), "by one process only");
    drop(claim);
    assert_eq!(std::fs::read_dir(dir.0.join(CLAIMS_DIR)).unwrap().count(), 0, "released in full");
}

/// EXP-2130: an update re-execs the daemon under the SAME pid.
#[cfg(unix)]
#[test]
fn a_re_execd_process_claim_is_taken_at_once() {
    let dir = temp_dir("pickup-claim-exec");
    let _holder = ClaimHolder::start(&dir.0, true);
    let mut claim = None;
    // The helper says "held" before it execs.
    for _ in 0..100 {
        claim = ClaimLock::try_acquire(&dir.0, "s-1").unwrap();
        if claim.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(claim.is_some());
}

/// EXP-2130: many processes' worth of contenders over one dead claim:
/// one gets it.
#[cfg(unix)]
#[test]
fn one_contender_takes_a_dead_claim() {
    let dir = temp_dir("pickup-claim-race");
    ClaimHolder::start(&dir.0, false).kill();
    let gate = std::sync::Barrier::new(16);
    let taken: Vec<ClaimLock> = std::thread::scope(|scope| {
        let runs: Vec<_> = (0..16)
            .map(|_| scope.spawn(|| {
                gate.wait();
                ClaimLock::try_acquire(&dir.0, "s-1").unwrap()
            }))
            .collect();
        runs.into_iter().filter_map(|run| run.join().unwrap()).collect()
    });
    assert_eq!(taken.len(), 1);
}

/// EXP-2130: what keeps the 30 s rule: a dead holder whose AGENT still
/// runs, and a claim an older build (no holder file) took after it.
#[cfg(unix)]
#[test]
fn a_dead_holders_live_agent_and_an_older_builds_claim_are_not_taken_over() {
    let dir = temp_dir("pickup-claim-agent");
    let mut agent = std::process::Command::new("sleep").arg("120").spawn().unwrap();
    ClaimHolder::start(&dir.0, false).kill();
    crate::run_registry::record(&dir.0, RunRecord { acp_child_pid: Some(agent.id()), ..record(&dir.0, "s-1") });
    let taken = ClaimLock::try_acquire(&dir.0, "s-1");
    agent.kill().unwrap();
    agent.wait().unwrap();
    assert!(taken.unwrap().is_none(), "its agent still runs");
    assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_some(), "the agent went");

    ClaimHolder::start(&dir.0, false).kill();
    let lock = ClaimLock::path(&dir.0, "s-1").unwrap();
    std::fs::remove_dir(&lock).unwrap();
    std::fs::create_dir(&lock).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(2);
    std::fs::File::open(&lock).unwrap().set_modified(later).unwrap();
    assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_none(), "an older build's");
}

#[test]
fn a_claim_is_exclusive_until_released() {
    let dir = temp_dir("pickup-claim");
    let first = ClaimLock::try_acquire(&dir.0, "s-1").unwrap().expect("first claim");
    assert!(dir.0.join(CLAIMS_DIR).join("s-1.lock").is_dir());
    assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_none());
    assert!(ClaimLock::try_acquire(&dir.0, "s-2").unwrap().is_some());
    drop(first);
    assert!(ClaimLock::try_acquire(&dir.0, "s-1").unwrap().is_some());
    assert!(ClaimLock::try_acquire(&dir.0, "../escape").is_err());
    assert!(ClaimLock::try_acquire(&dir.0, "").is_err());
}

#[derive(Default)]
struct FakeEngine {
    delivered: Mutex<Vec<(String, String)>>,
    /// EXP-1896: the delivered ids handed as no person's.
    wakes: Mutex<Vec<String>>,
    unqueued: Mutex<Vec<String>>,
    answers: Mutex<Vec<(String, serde_json::Value)>>,
    cards: Mutex<HashMap<String, String>>,
    killed: Mutex<Option<&'static str>>,
    done: AtomicBool,
    /// A turn in flight (`is_idle` = false).
    working: AtomicBool,
    /// #EXP-2085: the background tasks the run lists; its end takes
    /// them down.
    background: Mutex<Vec<String>>,
    /// EXP-1334: live plan-mode switches, in order.
    plan_switches: Mutex<Vec<bool>>,
    /// EXP-1334: the run's current plan mode (`None` = unknown).
    mode: Mutex<Option<bool>>,
    /// EXP-1334: live model switches, in order.
    model_switches: Mutex<Vec<String>>,
    /// EXP-1334: the run's current model (`None` = unknown).
    model: Mutex<Option<String>>,
    /// EXP-1280: answered tool cards delivered, in order:
    /// (message id, text, approved, fresh).
    answered: Mutex<Vec<(String, String, bool, bool)>>,
    /// S-4: the run's last activity (`None` = never reported).
    activity: Mutex<Option<std::time::Instant>>,
    /// #FEED-229: handed ids the agent has not read yet.
    unread: Mutex<HashSet<String>>,
    /// #EXP-1909: a kill does not finish the run at once (a live turn's
    /// stop grace): `done` stays false until the test sets it.
    lingers: AtomicBool,
    /// #EXP-1909: how many kills reached the engine.
    kills: std::sync::atomic::AtomicUsize,
}

impl FakeEngine {
    fn delivered_ids(&self) -> Vec<String> {
        self.delivered.lock().unwrap().iter().map(|(id, _)| id.clone()).collect()
    }
}

impl LiveEngine for FakeEngine {
    fn ended_background_tasks(&self) -> Vec<String> {
        match *self.killed.lock().unwrap() {
            Some(_) => self.background.lock().unwrap().clone(),
            None => Vec::new(),
        }
    }
    fn deliver(&self, message_id: String, text: String) {
        self.delivered.lock().unwrap().push((message_id, text));
    }
    fn deliver_wake(&self, message_id: String, text: String) {
        self.wakes.lock().unwrap().push(message_id.clone());
        self.deliver(message_id, text);
    }
    fn unqueue(&self, message_id: &str) {
        self.unqueued.lock().unwrap().push(message_id.to_string());
    }
    fn answer_card(&self, question_id: &str, card: &serde_json::Value) {
        self.answers.lock().unwrap().push((question_id.to_string(), card.clone()));
    }
    fn open_cards(&self) -> HashMap<String, String> {
        self.cards.lock().unwrap().clone()
    }
    fn kill(&self, outcome: &'static str) {
        *self.killed.lock().unwrap() = Some(outcome);
        self.kills.fetch_add(1, Ordering::SeqCst);
        if !self.lingers.load(Ordering::SeqCst) {
            self.done.store(true, Ordering::SeqCst);
        }
    }
    fn is_done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }
    fn is_idle(&self) -> bool {
        !self.working.load(Ordering::SeqCst)
    }
    fn suspend(&self) {
        self.kill("suspended");
    }
    fn set_plan_mode(&self, on: bool) {
        self.plan_switches.lock().unwrap().push(on);
        *self.mode.lock().unwrap() = Some(on);
    }
    fn deliver_answer(&self, message_id: String, text: String, approved: bool, fresh: bool) {
        if approved {
            *self.mode.lock().unwrap() = Some(false);
        }
        self.answered.lock().unwrap().push((message_id, text, approved, fresh));
    }
    fn plan_mode(&self) -> Option<bool> {
        *self.mode.lock().unwrap()
    }
    fn set_model(&self, model: &str) {
        self.model_switches.lock().unwrap().push(model.to_string());
        *self.model.lock().unwrap() = Some(model.to_string());
    }
    fn model(&self) -> Option<String> {
        self.model.lock().unwrap().clone()
    }
    fn last_activity(&self) -> Option<std::time::Instant> {
        *self.activity.lock().unwrap()
    }
    fn holds_unread(&self, message_id: &str) -> bool {
        self.unread.lock().unwrap().contains(message_id)
    }
}

/// #FEED-229: an idle engine holding a handed message it never read is
/// stranded only after [`HANDED_IDLE_REDELIVER`]; a turn in flight, a
/// read, or a re-delivery stops (and restarts) the clock.
#[test]
fn an_idle_engine_holding_an_unread_message_strands_it_after_a_minute() {
    let registry = LiveRegistry::default();
    let engine = Arc::new(FakeEngine::default());
    registry.insert("s1", engine.clone(), None);
    registry.mark_handed("s1", &["m1".to_string()]);
    engine.unread.lock().unwrap().insert("m1".to_string());
    let t0 = std::time::Instant::now();
    let at = |secs: u64| registry.live_views_at(t0 + std::time::Duration::from_secs(secs))["s1"].stranded.clone();
    assert!(at(0).is_empty());
    assert!(at(59).is_empty());
    assert_eq!(at(60), HashSet::from(["m1".to_string()]));
    // Mid-turn the message may still be read: never stranded, and the
    // clock starts over once the engine idles again.
    engine.working.store(true, Ordering::SeqCst);
    assert!(at(120).is_empty());
    engine.working.store(false, Ordering::SeqCst);
    assert!(at(121).is_empty());
    assert_eq!(at(181), HashSet::from(["m1".to_string()]));
    // A re-delivery restarts it.
    registry.mark_handed("s1", &["m1".to_string()]);
    assert!(at(182).is_empty());
    // Read: nothing to rescue.
    engine.unread.lock().unwrap().clear();
    assert!(at(1000).is_empty());
}

#[test]
fn the_registry_views_running_engines_and_prunes_done_ones() {
    let dir = temp_dir("pickup-registry");
    let registry = LiveRegistry::default();
    let running = Arc::new(FakeEngine::default());
    running.cards.lock().unwrap().insert("c1".to_string(), "q-1".to_string());
    running.cards.lock().unwrap().insert("c2".to_string(), "q-2".to_string());
    let done = Arc::new(FakeEngine::default());
    done.done.store(true, Ordering::SeqCst);
    registry.insert("s1", running.clone(), None);
    let claim = ClaimLock::try_acquire(&dir.0, "s2").unwrap();
    registry.insert("s2", done.clone(), claim);
    registry.mark_handed("s1", &["m1".to_string(), "m2".to_string()]);
    registry.mark_answered("s1", "c1");
    registry.settle_handed(&[consumed(message("m1", "s1", "t"))]);

    let views = registry.live_views();
    assert_eq!(views.keys().collect::<Vec<_>>(), vec!["s1"]);
    assert_eq!(views["s1"], LiveView {
        handed: HashSet::from(["m2".to_string()]),
        open_cards: HashMap::from([("c2".to_string(), "q-2".to_string())]),
        row_account: None,
        running_account: None,
        options: None,
        agent_model: None,
        stranded: HashSet::new(),
        ending: false,
    });
    assert!(registry.contains_live("s1"));
    assert!(!registry.contains_live("s2"));
    assert_eq!(registry.prune(), vec!["s2".to_string()]);
    assert_eq!(registry.session_ids(), vec!["s1".to_string()]);
    // The pruned entry's claim went with it.
    assert!(ClaimLock::try_acquire(&dir.0, "s2").unwrap().is_some());
}

/// S-4: a quiescent engine is suspended once it sat idle past the
/// timeout (a turn, a handed message or an open card resets the clock);
/// the row then resumes through the plan's `Resume`, never revived.
/// S-4: a turn that started and finished between two release beats
/// (the IDE samples once a minute) still restarts the quiet clock — the
/// engine's own activity clock and a handed message both count.
#[test]
fn release_idle_counts_activity_between_beats() {
    let registry = LiveRegistry::default();
    let chat = Arc::new(FakeEngine::default());
    registry.insert("chat", chat.clone(), None);
    let after = std::time::Duration::from_secs(600);
    let t0 = std::time::Instant::now();
    assert!(registry.release_idle(t0, after).is_empty());
    // A whole turn between beats: never seen busy, but it was active.
    *chat.activity.lock().unwrap() = Some(t0 + std::time::Duration::from_secs(300));
    assert!(registry.release_idle(t0 + after, after).is_empty(), "active 300 s ago");
    assert!(registry
        .release_idle(t0 + std::time::Duration::from_secs(899), after)
        .is_empty());
    // A message handed AND consumed between beats restarts it too.
    let t1 = t0 + std::time::Duration::from_secs(890);
    registry.mark_handed("chat", &["m1".to_string()]);
    registry.forget_handed("chat", "m1");
    assert!(registry.release_idle(t1, after).is_empty());
    assert!(registry
        .release_idle(t0 + std::time::Duration::from_secs(900), after)
        .is_empty(), "the handed message reset the clock");
    assert_eq!(registry.release_idle(t1 + after, after), vec!["chat".to_string()]);
    assert_eq!(*chat.killed.lock().unwrap(), Some("suspended"));
}

#[test]
fn release_idle_suspends_quiet_engines_after_the_timeout() {
    let registry = LiveRegistry::default();
    let quiet = Arc::new(FakeEngine::default());
    let busy = Arc::new(FakeEngine::default());
    let carded = Arc::new(FakeEngine::default());
    busy.working.store(true, Ordering::SeqCst);
    carded.cards.lock().unwrap().insert("c1".to_string(), "q-1".to_string());
    registry.insert("quiet", quiet.clone(), None);
    registry.insert("busy", busy.clone(), None);
    registry.insert("carded", carded.clone(), None);
    let t0 = std::time::Instant::now();
    let after = std::time::Duration::from_secs(60);
    assert!(registry.release_idle(t0, after).is_empty());
    assert!(registry.release_idle(t0 + std::time::Duration::from_secs(59), after).is_empty());
    // A handed message restarts the quiet stretch.
    registry.mark_handed("quiet", &["m1".to_string()]);
    assert!(registry.release_idle(t0 + std::time::Duration::from_secs(61), after).is_empty());
    registry.forget_handed("quiet", "m1");
    let t1 = t0 + std::time::Duration::from_secs(62);
    assert!(registry.release_idle(t1, after).is_empty());
    assert_eq!(registry.release_idle(t1 + after, after), vec!["quiet".to_string()]);
    assert_eq!(*quiet.killed.lock().unwrap(), Some("suspended"), "the process stops, the session stays");
    assert!(busy.killed.lock().unwrap().is_none());
    assert!(carded.killed.lock().unwrap().is_none());
    assert_eq!(registry.prune(), vec!["quiet".to_string()]);
    // The idle row's next message resumes it; the released root is held
    // from a revive (its engine ran here).
    let row = session("quiet", "idle", DEV, "2026-10-01T00:00:00Z");
    let views = registry.live_views();
    let held = registry.revive_held();
    assert!(held.contains("quiet"));
    let actions = plan(PickupInput {
        device_id: DEV,
        sessions: std::slice::from_ref(&row),
        messages: &[message("m2", "quiet", "2026-10-02T00:00:00Z")],
        live: &views,
        in_flight: &HashSet::new(),
        revive_held: &held,
        wall_due: &HashSet::new(),
        moves: &[],
        member_inputs: &MemberInputs::default(),
        sessions_complete: true,
    });
    let actions: Vec<&PickupAction> = actions.iter().filter(|action| action.session_id() == "quiet").collect();
    assert!(
        matches!(actions.as_slice(), [PickupAction::Resume { messages, .. }] if messages[0].id == "m2"),
        "{actions:?}"
    );
}

/// #FEED-336: an idle-released engine is ENDING until it is done: a
/// message arriving while it stops is planned to nobody (never handed to
/// the process on its way out), and once it is done the row resumes a
/// NEW run carrying it.
#[test]
fn a_message_during_an_idle_release_waits_for_the_stop_then_resumes() {
    let registry = LiveRegistry::default();
    let chat = Arc::new(FakeEngine::default());
    chat.lingers.store(true, Ordering::SeqCst);
    registry.insert("chat", chat.clone(), None);
    let t0 = std::time::Instant::now();
    let after = std::time::Duration::from_secs(60);
    assert!(registry.release_idle(t0, after).is_empty());
    assert_eq!(registry.release_idle(t0 + after, after), vec!["chat".to_string()]);
    assert_eq!(*chat.killed.lock().unwrap(), Some("suspended"));
    assert!(!chat.is_done(), "still stopping");
    assert!(registry.is_ending("chat"));
    let row = session("chat", "idle", DEV, "2026-10-01T00:00:00Z");
    let pending = [message("m1", "chat", "2026-10-02T00:00:00Z")];
    let pass = |registry: &LiveRegistry| {
        plan(PickupInput {
            device_id: DEV,
            sessions: std::slice::from_ref(&row),
            messages: &pending,
            live: &registry.live_views(),
            in_flight: &HashSet::new(),
            revive_held: &registry.revive_held(),
            wall_due: &HashSet::new(),
            moves: &[],
            member_inputs: &MemberInputs::default(),
            sessions_complete: true,
        })
    };
    let stopping = pass(&registry);
    assert!(stopping.is_empty(), "nothing handed to, nothing started beside, a stopping engine: {stopping:?}");
    // A second beat never suspends it again.
    assert!(registry.release_idle(t0 + after * 3, after).is_empty());
    assert_eq!(chat.kills.load(Ordering::SeqCst), 1);
    // Done: the next pass resumes the row with the message.
    chat.done.store(true, Ordering::SeqCst);
    assert!(!registry.is_ending("chat"));
    let resumed = pass(&registry);
    assert!(
        matches!(resumed.as_slice(), [PickupAction::Resume { messages, .. }] if messages[0].id == "m1"),
        "{resumed:?}"
    );
    assert!(chat.delivered_ids().is_empty(), "the old process never saw it");
}

/// #FEED-333: a message stranded, handed again and stranded AGAIN on
/// the same engine retires it (ending, suspended, once); the next pass
/// after it is done resumes a NEW run with the message. A second look
/// in the same pass, before the re-delivery, retires nothing; the beat
/// asks for a pass while such a message waits.
#[test]
fn a_message_stranded_twice_retires_the_engine_for_a_new_run() {
    let registry = LiveRegistry::default();
    let stuck = Arc::new(FakeEngine::default());
    stuck.lingers.store(true, Ordering::SeqCst);
    registry.insert("s1", stuck.clone(), None);
    registry.mark_handed("s1", &["m1".to_string()]);
    stuck.unread.lock().unwrap().insert("m1".to_string());
    assert!(registry.holds_unread_idle(), "the beat runs a pass");
    let t0 = std::time::Instant::now();
    let at = |secs: u64| registry.live_views_at(t0 + std::time::Duration::from_secs(secs))["s1"].clone();
    assert!(at(0).stranded.is_empty());
    assert_eq!(at(60).stranded, HashSet::from(["m1".to_string()]));
    // The same pass may look twice: still a re-delivery, no retirement.
    assert_eq!(at(61).stranded, HashSet::from(["m1".to_string()]));
    assert_eq!(stuck.kills.load(Ordering::SeqCst), 0);
    // Re-delivered (revoke + deliver), and again never read.
    registry.forget_handed("s1", "m1");
    registry.mark_handed("s1", &["m1".to_string()]);
    assert!(at(62).stranded.is_empty());
    let retired = at(122);
    assert!(retired.stranded.is_empty() && retired.ending, "{retired:?}");
    assert_eq!(*stuck.killed.lock().unwrap(), Some("suspended"));
    assert!(registry.is_ending("s1"));
    assert!(!registry.holds_unread_idle(), "a stopping engine asks for nothing");
    assert!(at(500).ending);
    assert_eq!(stuck.kills.load(Ordering::SeqCst), 1, "retired once");
    // Done: the row resumes a new run carrying the message.
    stuck.done.store(true, Ordering::SeqCst);
    let row = session("s1", "idle", DEV, "2026-10-01T00:00:00Z");
    let actions = plan(PickupInput {
        device_id: DEV,
        sessions: std::slice::from_ref(&row),
        messages: &[message("m1", "s1", "2026-10-02T00:00:00Z")],
        live: &registry.live_views(),
        in_flight: &HashSet::new(),
        revive_held: &registry.revive_held(),
        wall_due: &HashSet::new(),
        moves: &[],
        member_inputs: &MemberInputs::default(),
        sessions_complete: true,
    });
    assert!(
        matches!(actions.as_slice(), [PickupAction::Resume { messages, .. }] if messages[0].id == "m1"),
        "{actions:?}"
    );
}

/// #FEED-336: a stranded handed message is re-delivered as a delivery
/// (after its revoke), never folded into a reconfigure the same pass
/// planned: the switch skips what the engine holds handed and lost it.
#[test]
fn a_stranded_message_is_redelivered_not_carried_by_a_reconfigure() {
    let launched = session("s1", "idle", DEV, "t");
    let row = WorkItem { effort: Some("high".to_string()), ..launched.clone() };
    let options = Some(LaunchedOptions::of(&launched, Some(Vec::new())));
    let m1 = message("m1", "s1", "t1");
    let stranded = LiveView {
        options: options.clone(),
        stranded: HashSet::from(["m1".to_string()]),
        ..handed(&["m1"])
    };
    let actions = Pass::new(vec![row.clone()], vec![m1.clone()]).live("s1", stranded).run();
    assert_eq!(
        actions,
        vec![
            PickupAction::Revoke { session_id: "s1".to_string(), message_id: "m1".to_string() },
            PickupAction::Deliver { session_id: "s1".to_string(), messages: vec![m1.clone()] },
        ]
    );
    // A fresh message still carries the reconfigure.
    let fresh = Pass::new(vec![row], vec![m1]).live("s1", LiveView { options, ..LiveView::default() }).run();
    assert!(matches!(fresh.as_slice(), [PickupAction::Switch { account, .. }] if account.is_empty()), "{fresh:?}");
}

// ---- launch_queued / deliver_messages over the wire ----

const CLAIM_OK: &str = r#"{"result":{"data":{"txid":"1"}}}"#;
const BRIEF_OK: &str = r#"{"result":{"data":{"brief":"Review the login page.","teamPrompt":null,"agentInstructions":null,"parentBranch":null}}}"#;
const REPLY_OK: &str = r#"{"result":{"data":{"messageId":"m-reply","txid":"2"}}}"#;

/// What the fake host's spawn saw.
#[derive(Debug, Clone, PartialEq)]
struct Spawned {
    session_id: String,
    prompt: Option<String>,
    seed_message_id: Option<String>,
    /// #EXP-2085: the relaunch note the spawn carried.
    start_note: Option<String>,
}

struct Host {
    deps: PickupDeps,
    engine: Arc<FakeEngine>,
    spawned: Arc<Mutex<Vec<Spawned>>>,
    /// EXP-1334: the launch options each spawn ran with.
    launched: Arc<Mutex<Vec<crate::LaunchOptions>>>,
    /// #FEED-237: the delivery acks (session id, ids), in order.
    acks: Arc<Mutex<Vec<(String, Vec<String>)>>>,
    /// Claims key roots and replies seal through the process-global
    /// seal service: serialised with the tests that install one, so a
    /// host never keys its roots in another test's fake. Last = dropped last.
    /// #EDE-97: these tests are about the pickup's flow, not sealing:
    /// their device replies go as into a clear tree.
    _plain: crate::sealing::test_support::PlainGuard,
    _serial: crate::sealing::test_support::Serial,
}

fn host(base: &str, data_dir: &Path, tweak: impl FnOnce(&mut crate::CodingDeps)) -> Host {
    let serial = crate::sealing::test_support::serial();
    let mut coding = make_deps(
        base,
        data_dir,
        Arc::new(FakeWorktrees { worktree: data_dir.join("unused"), seen: Default::default() }),
    );
    // No claude transcripts anywhere: a resume re-seeds.
    coding.claude_projects_root = Some(data_dir.join("empty-projects"));
    tweak(&mut coding);
    let options = crate::LaunchOptions::defaults_for(&coding.settings, CodingAgent::Claude);
    let engine = Arc::new(FakeEngine::default());
    let spawned = Arc::new(Mutex::new(Vec::new()));
    let (launch_engine, launch_seen) = (Arc::clone(&engine), Arc::clone(&spawned));
    let launched = Arc::new(Mutex::new(Vec::new()));
    let launched_seen = Arc::clone(&launched);
    let launch: LaunchFn = Arc::new(move |prepared: crate::PreparedLaunch| {
        launched_seen.lock().unwrap().push(prepared.acp.options.clone());
        launch_seen.lock().unwrap().push(Spawned {
            session_id: prepared.session_id.clone(),
            prompt: prepared.acp.prompt.clone(),
            seed_message_id: prepared.seed_message_id.clone(),
            start_note: prepared.start_note.clone(),
        });
        Ok(Arc::clone(&launch_engine) as Arc<dyn LiveEngine>)
    });
    let live = Arc::new(LiveRegistry::default());
    let acks = Arc::new(Mutex::new(Vec::new()));
    let acks_seen = Arc::clone(&acks);
    live.set_delivered_sink(Some(Arc::new(move |session_id: &str, ids: Vec<String>| {
        acks_seen.lock().unwrap().push((session_id.to_string(), ids));
    })));
    Host {
        deps: PickupDeps {
            coding: Arc::new(coding),
            device_id: DEV.to_string(),
            device_label: "testbox".to_string(),
            options,
            live,
            launch,
            issue_identifiers: Arc::new(|_root: &str| Vec::new()),
        },
        engine,
        spawned,
        launched,
        acks,
        _plain: crate::sealing::test_support::allow_plain(),
        _serial: serial,
    }
}

fn procedures(requests: &Mutex<Vec<String>>) -> Vec<String> {
    requests
        .lock()
        .unwrap()
        .iter()
        .map(|request| {
            let path = request.split_whitespace().nth(1).unwrap_or_default();
            let path = path.split('?').next().unwrap_or_default();
            path.trim_start_matches("/api/trpc/").to_string()
        })
        .collect()
}

/// #EXP-2119 (session-brief.json AWAITS): a group chat's brief says
/// nothing: no first prompt at the claim, on a revive or on a wake; the
/// pending message is the first turn. Without the field (an older
/// server) the `empty` text is sent as before.
#[test]
fn a_brief_that_awaits_its_message_launches_without_a_prompt() {
    let brief = |awaits: &str| {
        format!(r#"{{"result":{{"data":{{"brief":"Wait for the next message.","teamPrompt":null,"agentInstructions":null,"parentBranch":null{awaits}}}}}}}"#)
    };
    for (field, prompt) in [(r#","awaitsMessage":true"#, None), ("", Some("Wait for the next message.".to_string()))] {
        let dir = temp_dir("pickup-awaits");
        let (base, _requests) = canned_server_recording(vec![
            (200, CLAIM_OK.to_string()),
            (200, brief(field)),
            (200, RESOLVE_NONE.to_string()),
            (200, SKILLS_NONE.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        launch_queued(&session("sess-1", "queued", DEV, "2026-10-01T00:00:00Z"), &host.deps).unwrap();
        assert_eq!(host.spawned.lock().unwrap().iter().map(|s| s.prompt.clone()).collect::<Vec<_>>(), [prompt], "{field}");
    }
    // A wake with no conversation left: the message alone is the turn.
    let dir = temp_dir("pickup-awaits-wake");
    let (base, _requests) = canned_server_recording(vec![
        (200, brief(r#","awaitsMessage":true"#)),
        (200, RESOLVE_NONE.to_string()),
        (200, SKILLS_NONE.to_string()),
        (200, r#"{"result":{"data":{"txid":"1"}}}"#.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let row = session("sess-1", "idle", DEV, "2026-10-01T00:00:00Z");
    resume_session(&row, &[message("m1", "sess-1", "2026-10-01T00:00:01Z")], &host.deps).unwrap();
    assert_eq!(host.spawned.lock().unwrap()[0].prompt.as_deref(), Some("body of m1"));
}

#[test]
fn a_queued_repo_less_row_is_claimed_briefed_prepared_and_registered() {
    let dir = temp_dir("pickup-launch");
    let (base, requests) = canned_server_recording(vec![
        (200, CLAIM_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let row = session("sess-1", "queued", DEV, "2026-10-01T00:00:00Z");

    let outcome = launch_queued(&row, &host.deps).unwrap();
    assert!(matches!(outcome, LaunchQueued::Launched { ref session_id } if session_id == "sess-1"));
    assert_eq!(
        procedures(&requests),
        vec!["sessions.claim", "sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch"]
    );
    let claim = requests.lock().unwrap()[0].clone();
    // EXP-1252: the claim names this device (one writer).
    assert!(claim.ends_with(r#"{"sessionId":"sess-1","deviceId":"dev-1"}"#), "{claim}");
    assert_eq!(
        *host.spawned.lock().unwrap(),
        vec![Spawned {
            session_id: "sess-1".to_string(),
            prompt: Some("Review the login page.".to_string()),
            seed_message_id: None,
            start_note: None,
        }]
    );
    assert!(host.deps.live.contains_live("sess-1"));
    // The registry entry holds the claim.
    assert!(ClaimLock::try_acquire(&host.deps.coding.data_dir, "sess-1").unwrap().is_none());
    // A second pass skips it without a request.
    let again = launch_queued(&row, &host.deps).unwrap();
    assert!(matches!(again, LaunchQueued::Skipped { reason: "already live" }));
    assert_eq!(requests.lock().unwrap().len(), 4);
}

/// #FEED-321: a host draining for an update claims nothing: the claim
/// would read as a start in flight and hold the drain itself.
#[test]
fn a_draining_host_claims_nothing() {
    let dir = temp_dir("pickup-drain");
    let (base, requests) = canned_server_recording(vec![]);
    let host = host(&base, &dir.0, |_| {});
    let row = session("sess-1", "queued", DEV, "t");
    assert!(hold_turns(true));
    let outcome = launch_queued(&row, &host.deps).unwrap();
    hold_turns(false);
    assert!(matches!(outcome, LaunchQueued::Skipped { reason: SKIPPED_DRAINING }));
    assert!(requests.lock().unwrap().is_empty(), "no claim");
    assert!(!host.deps.live.is_unsettled("sess-1"));
    // The claim lock is free again for the next pass.
    assert!(ClaimLock::try_acquire(&dir.0, "sess-1").unwrap().is_some());
}

/// #FEED-321: an attempt counts as starting for a bounded while only.
#[test]
fn a_start_in_flight_counts_until_the_bound() {
    let now = std::time::Instant::now();
    assert!(!starts_in_flight([], now));
    assert!(starts_in_flight([now], now));
    assert!(starts_in_flight([now - (START_HOLD_MAX - std::time::Duration::from_secs(1))], now));
    assert!(!starts_in_flight([now - START_HOLD_MAX], now), "a hung start holds no restart");
    assert!(starts_in_flight([now - START_HOLD_MAX * 2, now], now), "a fresh one beside it does");
}

#[test]
fn a_row_another_process_or_device_holds_is_skipped_without_a_request() {
    let dir = temp_dir("pickup-skip");
    let (base, requests) = canned_server_recording(vec![]);
    let host = host(&base, &dir.0, |_| {});
    let _held = ClaimLock::try_acquire(&dir.0, "sess-1").unwrap().unwrap();
    let row = session("sess-1", "queued", DEV, "t");
    assert!(matches!(
        launch_queued(&row, &host.deps).unwrap(),
        LaunchQueued::Skipped { reason: "claimed by another process" }
    ));
    let elsewhere = session("sess-2", "queued", "dev-2", "t");
    assert!(matches!(
        launch_queued(&elsewhere, &host.deps).unwrap(),
        LaunchQueued::Skipped { reason: "another device" }
    ));
    let running = session("sess-3", "running", DEV, "t");
    assert!(matches!(
        launch_queued(&running, &host.deps).unwrap(),
        LaunchQueued::Skipped { reason: "not queued" }
    ));
    assert!(requests.lock().unwrap().is_empty());
}

/// The host retries a contended wake on its timer (the holder may be the
/// process this one replaced, its claim stale seconds later), so it must
/// hear contention apart from "nothing pending" and from a refusal.
#[test]
fn a_wake_another_process_holds_is_contended_not_refused() {
    let dir = temp_dir("pickup-wake-contended");
    let (base, requests) = canned_server_recording(vec![]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let held = ClaimLock::try_acquire(&dir.0, "sess-1").unwrap().unwrap();
    let row = session("sess-1", "idle", DEV, "t");
    let rows = vec![message("m1", "sess-1", "t")];
    assert_eq!(resume_session(&row, &rows, &host.deps), Err(WakeError::Contended));
    assert_eq!(deliver_messages("sess-1", &rows, &host.deps), Err(WakeError::Contended));
    // No request, no spawn, no reply: nothing was refused.
    assert!(requests.lock().unwrap().is_empty());
    assert!(host.spawned.lock().unwrap().is_empty());
    assert!(!host.deps.live.refused_before("sess-1", &rows.iter().collect::<Vec<_>>()));
    // Nothing pending is still an EMPTY delivery, not contention.
    drop(held);
    assert_eq!(deliver_messages("sess-1", &[], &host.deps), Ok(Vec::new()));
}

/// #FEED-336 (the 23cf0f7e / ab3ea1a8 logs): a delivery planned before
/// the idle release suspended the engine reaches it while it stops: it
/// is refused (`Stopping`, the host retries), nothing is handed to the
/// old process nor acked; once that is done the same message wakes a
/// NEW run as its seed, and nothing is lost.
#[test]
fn a_delivery_racing_an_idle_release_resumes_a_new_run() {
    let dir = temp_dir("pickup-release-race");
    let (base, requests) = canned_server_recording(vec![
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()),
        (200, SKILLS_NONE.to_string()),
        (200, r#"{"result":{"data":{"txid":"1"}}}"#.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let old = Arc::new(FakeEngine::default());
    old.lingers.store(true, Ordering::SeqCst);
    host.deps.live.insert("sess-1", old.clone(), None);
    let now = std::time::Instant::now();
    assert_eq!(host.deps.live.release_idle(now, std::time::Duration::ZERO), vec!["sess-1".to_string()]);
    let row = session("sess-1", "idle", DEV, "t");
    let rows = vec![message("m1", "sess-1", "t1")];
    // Still stopping: a Deliver and a Resume alike are refused.
    assert_eq!(deliver_messages("sess-1", &rows, &host.deps), Err(WakeError::Stopping));
    assert_eq!(resume_session(&row, &rows, &host.deps), Err(WakeError::Stopping));
    assert!(old.delivered_ids().is_empty(), "never handed to the stopping process");
    assert!(host.acks.lock().unwrap().is_empty(), "nor acked received");
    assert!(host.spawned.lock().unwrap().is_empty());
    assert!(requests.lock().unwrap().is_empty());
    assert!(!host.deps.live.refused_before("sess-1", &rows.iter().collect::<Vec<_>>()), "no refusal backoff");
    // Done: the message seeds a new run.
    old.done.store(true, Ordering::SeqCst);
    assert_eq!(resume_session(&row, &rows, &host.deps), Ok(vec!["m1".to_string()]));
    let spawned = host.spawned.lock().unwrap().clone();
    assert_eq!(spawned.len(), 1);
    assert_eq!(spawned[0].seed_message_id.as_deref(), Some("m1"));
    assert!(old.delivered_ids().is_empty());
    let live = host.deps.live.get("sess-1").expect("the new run is registered");
    assert_eq!(Arc::as_ptr(&live) as *const (), Arc::as_ptr(&host.engine) as *const ());
    assert!(!host.deps.live.is_ending("sess-1"));
    assert_eq!(host.deps.live.handed("sess-1"), HashSet::from(["m1".to_string()]));
}

/// #EXP-1492: after a self-update the app being replaced still held the
/// claims of the agents it had just revived; the new process found them
/// contended, SETTLED them as "another process runs it", and never
/// revived or continued them once that process exited — an interrupted
/// run read busy with no process until the watchdog put it on a person.
/// A contended revive/continuation is held briefly and tried again; only
/// a claim held past MAX_CONTENDED_ATTEMPTS leaves it to its holder.
#[test]
fn a_revive_or_continuation_another_process_holds_is_retried_not_settled() {
    let dir = temp_dir("pickup-revive-contended");
    let (base, requests) = canned_server_recording(vec![]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "t1"));
    let held_agent = ClaimLock::try_acquire(&dir.0, "a1").unwrap().unwrap();
    let held_chat = ClaimLock::try_acquire(&dir.0, "t1").unwrap().unwrap();
    let root = agent("a1", SESSION_STATUS_IDLE);
    let chat = interrupted(session("t1", SESSION_STATUS_RUNNING, DEV, "t"), "restarted", Some(true));
    assert!(chat.continue_interruption().is_some());

    assert_eq!(revive_session(&root, &host.deps), Err(WakeError::Contended));
    assert_eq!(continue_interrupted(&chat, &host.deps), Err(WakeError::Contended));
    // Held for a moment, not for good: no attempt counted, nothing settled.
    let held = host.deps.live.revive_held();
    assert!(held.contains("a1") && held.contains("t1"));
    for id in ["a1", "t1"] {
        let state = *locked(&host.deps.live.revives).get(id).unwrap();
        assert!(!state.settled, "{id} settled on a contended claim");
        assert_eq!(state.attempts, 0);
        locked(&host.deps.live.revives).get_mut(id).unwrap().not_before = std::time::Instant::now();
    }
    // Past the hold the plan offers both again.
    assert!(host.deps.live.revive_held().is_empty());
    let mut pass = Pass::new(vec![root.clone(), chat.clone()], Vec::new());
    pass.revive_held = host.deps.live.revive_held();
    let planned: Vec<String> = pass.run().into_iter().map(|action| action.session_id().to_string()).collect();
    assert_eq!(planned, vec!["a1", "t1"]);
    assert!(requests.lock().unwrap().is_empty());
    assert!(host.spawned.lock().unwrap().is_empty());

    // A holder that keeps the claim past the retries runs the session.
    for _ in 1..MAX_CONTENDED_ATTEMPTS - 1 {
        assert_eq!(revive_session(&root, &host.deps), Err(WakeError::Contended));
    }
    assert_eq!(revive_session(&root, &host.deps), Ok(()));
    assert!(locked(&host.deps.live.revives).get("a1").unwrap().settled);
    drop((held_agent, held_chat));
}

#[test]
fn a_refused_claim_skips_the_row_and_frees_the_lock() {
    let dir = temp_dir("pickup-claim-refused");
    let (base, requests) = canned_server_recording(vec![(
        409,
        r#"{"error":{"message":"Session already claimed","code":-32009,"data":{"code":"CONFLICT","httpStatus":409}}}"#
            .to_string(),
    )]);
    let host = host(&base, &dir.0, |_| {});
    let row = session("sess-1", "queued", DEV, "t");
    assert!(matches!(
        launch_queued(&row, &host.deps).unwrap(),
        LaunchQueued::Skipped { reason: "claim refused" }
    ));
    assert_eq!(procedures(&requests), vec!["sessions.claim"]);
    assert!(host.spawned.lock().unwrap().is_empty());
    assert!(ClaimLock::try_acquire(&dir.0, "sess-1").unwrap().is_some());
}

/// A session moved to another device between the claim and the brief is the
/// new device's: no reply, no report, no run, and the lock is free again.
#[test]
fn a_session_that_moves_away_before_its_brief_is_skipped_silently() {
    let dir = temp_dir("pickup-brief-moved");
    let (base, requests) = canned_server_recording(vec![
        (200, CLAIM_OK.to_string()),
        (
            409,
            r#"{"error":{"message":"This session runs on another device","code":-32009,"data":{"code":"CONFLICT","httpStatus":409}}}"#
                .to_string(),
        ),
        // Read only by a start that says it failed.
        (200, REPLY_OK.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let row = session("sess-1", "queued", DEV, "t");
    assert!(matches!(
        launch_queued(&row, &host.deps).unwrap(),
        LaunchQueued::Skipped { reason: "another device" }
    ));
    assert_eq!(procedures(&requests), vec!["sessions.claim", "sessions.brief"]);
    assert!(host.spawned.lock().unwrap().is_empty());
    assert!(!host.deps.live.is_unsettled("sess-1"), "no second attempt");
    assert!(ClaimLock::try_acquire(&dir.0, "sess-1").unwrap().is_some());
}

/// EXP-1374 (FEED-135): a failed start posts "Could not start: …" as
/// the session's reply, consumes the messages it tried and idles the
/// row (never ends it), so the next message launches it again.
#[test]
fn a_failed_start_replies_consumes_the_tried_messages_and_idles() {
    // A key holder another test installs would seal the reply.
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-failed-start");
    let (base, requests) = canned_server_recording(vec![
        (200, REPLY_OK.to_string()),
        (200, CONSUME_OK.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    fail_start(
        "sess-1",
        "git worktree add: fatal: invalid reference: origin/exp/session-c0",
        &["m1".to_string(), "m2".to_string()],
        &host.deps,
    );
    assert_eq!(
        procedures(&requests),
        vec!["sessions.reply", "sessions.consume", "sessions.report"]
    );
    let requests = requests.lock().unwrap();
    assert!(
        requests[0].contains("Could not start: its base branch `exp/session-c0` is not on origin."),
        "{}",
        requests[0]
    );
    assert!(requests[1].contains(r#""messageIds":["m1","m2"]"#), "{}", requests[1]);
    assert!(requests[2].contains(r#""status":"idle""#), "{}", requests[2]);
    assert!(!requests[2].contains("ended"), "{}", requests[2]);
    // EXP-1536: shown as failed, never idle.
    assert!(requests[2].contains(r#""kind":"start_failed""#), "{}", requests[2]);
    drop(requests);
    // The consumed ids are the pickup's own now: never handed again.
    let pending = vec![message("m1", "sess-1", "t"), message("m3", "sess-1", "t")];
    let mut refs: Vec<&WorkMessage> = pending.iter().collect();
    host.deps.live.take_owed(&mut refs, &[]);
    assert_eq!(refs.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["m3"]);
}

/// #FEED-297 regression: a failed start in a keyed tree reached the
/// Assistant that started it (another tree) as "A private chat
/// replied." four times, never the reason: the device's reply carried
/// no copy for the listening tree. It now seals one per keyed tree.
#[test]
fn a_device_reply_in_a_keyed_tree_carries_a_copy_for_every_listening_tree() {
    let _serial = crate::sealing::test_support::serial();
    let fake = crate::sealing::test_support::install_fake();
    fake.keyring.note_sessions(&[WorkItem {
        id: "fs-child".into(),
        root_id: Some("fs-child".into()),
        ..Default::default()
    }]);
    let assistant = crate::sealing::generate_tree_key();
    fake.keyring.insert_secret("fs-assistant", 3, assistant.secret);
    let listeners = format!(
        r#"{{"result":{{"data":[{{"rootId":"fs-assistant","epoch":3,"publicKey":"{}"}},{{"rootId":"fs-keyless"}}]}}}}"#,
        crate::sealing::b64url_encode(&assistant.public)
    );
    let (base, requests) = canned_server_recording(vec![(200, listeners), (200, REPLY_OK.to_string())]);
    let trpc = api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into())));
    let reason = start_failure("claude did not start: it answered nothing for 90s at startup, 3 times in a row");
    let replied = device_reply(&trpc, "fs-child", &reason);
    let requests = requests.lock().unwrap().clone();
    let sent: serde_json::Value = serde_json::from_str(requests[1].split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap_or_default();
    let copies = sent["listenerCopies"].as_array().cloned().unwrap_or_default();
    let opened = copies
        .first()
        .and_then(|copy| crate::sealing::open_body("fs-assistant", copy["body"].as_str()?).text);
    let own = sent["body"].as_str().unwrap_or_default().to_string();
    crate::sealing::uninstall();
    assert_eq!(replied.as_deref(), Ok("m-reply"));
    assert_eq!(procedures(&Mutex::new(requests)), vec!["sessions.listeners", "sessions.reply"]);
    assert!(own.starts_with("exp-sealed:v1:"), "never in clear: {own}");
    assert_eq!(copies.len(), 1, "the keyless tree gets the neutral line: {copies:?}");
    assert_eq!(copies[0]["rootId"], "fs-assistant");
    assert_eq!(opened.as_deref(), Some(reason.as_str()));
}

/// #FEED-306: a start the device's memory pressure failed reaches the
/// session (and its parent) naming the slice, its use and the scope
/// holding the most, never a generic error.
#[test]
fn a_start_failed_under_memory_pressure_says_so() {
    let reason = "Device is under memory pressure (expbg.slice 16.4 GB of 16.0 GB; run-exp-52fdfc7f.scope holds 12.6 GB): claude did not start, it answered nothing at startup, 2 times in a row";
    assert_eq!(start_failure(reason), format!("Could not start: {reason}"));
}

/// #EXP-1411: a base branch origin does not have reads as what to do,
/// never as git's raw error; any other error is passed on as it is.
#[test]
fn a_missing_base_branch_reads_as_what_to_do() {
    let friendly = "Could not start: its base branch `exp/session-c0` is not on origin. Push `exp/session-c0`, then send this session a message.";
    for error in [
        "git worktree add -b exp/x from origin/exp/session-c0: fatal: invalid reference: origin/exp/session-c0",
        "git: git worktree add: fatal: invalid reference: origin/exp/session-c0\nmore",
    ] {
        assert_eq!(start_failure(error), friendly);
    }
    assert_eq!(start_failure("git worktree add: disk full"), "Could not start: git worktree add: disk full");
    // Nothing named after the prefix: nothing to tell.
    let bare = "fatal: invalid reference: origin/";
    assert_eq!(start_failure(bare), format!("Could not start: {bare}"));
    assert_eq!(start_failure("fatal: invalid reference: main"), "Could not start: fatal: invalid reference: main");
}

/// EXP-1536 (FEED-168): the failed start's report = idle, not busy, the
/// device named, and the handled `start_failed` flag (no wall said, no
/// push), so the row reads `Couldn't start` under Needs you.
#[test]
fn a_failed_start_reports_start_failed_never_plain_idle() {
    let report = start_failed_report(Some(DEV), "2026-11-01T10:00:00.000Z");
    assert_eq!(
        serde_json::to_value(&report).unwrap(),
        serde_json::json!({
            "deviceId": DEV,
            "status": "idle",
            "busy": false,
            "blocked": {
                "kind": "start_failed",
                "agent": "",
                "window": "",
                "resetsAt": null,
                "since": "2026-11-01T10:00:00.000Z",
                "handled": true,
            },
        })
    );
}

/// EXP-1542: a start the runner restarted before it began
/// ([`settle_unstarted_on`]) replies [`UNSTARTED_REPLY`] and reports
/// `start_failed` stamped with this device, never plain idle.
#[test]
fn an_unstarted_session_reports_start_failed_never_plain_idle() {
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let (base, requests) =
        canned_server_recording(vec![(200, REPLY_OK.to_string()), (200, REPORT_OK.to_string())]);
    let dir = temp_dir("pickup-unstarted");
    let host = host(&base, &dir.0, |_| {});
    settle_unstarted_on(&*host.deps.coding.work, "sess-1", Some(DEV));
    assert_eq!(procedures(&requests), vec!["sessions.reply", "sessions.report"]);
    let requests = requests.lock().unwrap();
    assert!(requests[0].contains("the runner restarted before it began"), "{}", requests[0]);
    assert!(requests[1].contains(r#""status":"idle""#), "{}", requests[1]);
    assert!(requests[1].contains(r#""kind":"start_failed""#), "{}", requests[1]);
    assert!(requests[1].contains(r#""handled":true"#), "{}", requests[1]);
    assert!(requests[1].contains(&format!(r#""deviceId":"{DEV}""#)), "{}", requests[1]);
}

/// #FEED-183: a resume the launcher failed ("install git credentials:
/// create: File exists") is replied and reported idle AND failed
/// (`start_failed`, handled), never plain idle.
#[test]
fn a_failed_resume_replies_and_reports_start_failed() {
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-failed-wake");
    let (base, requests) =
        canned_server_recording(vec![(200, REPLY_OK.to_string()), (200, REPORT_OK.to_string())]);
    let host = host(&base, &dir.0, |_| {});
    fail_wake(
        "sess-1",
        "Couldn't resume this session: git: install git credentials: create: File exists (os error 17)",
        &host.deps,
    );
    assert_eq!(procedures(&requests), vec!["sessions.reply", "sessions.report"]);
    let requests = requests.lock().unwrap();
    assert!(requests[0].contains("Couldn't resume this session: git: install git credentials"), "{}", requests[0]);
    assert!(requests[1].contains(r#""status":"idle""#), "{}", requests[1]);
    assert!(requests[1].contains(r#""kind":"start_failed""#), "{}", requests[1]);
    assert!(requests[1].contains(r#""handled":true"#), "{}", requests[1]);
    assert!(!requests[1].contains("ended"), "{}", requests[1]);
}

/// #FEED-183: a server that rejects the `start_failed` kind (before
/// #EXP-1536 A lands) still gets the row idled, never left running.
#[test]
fn a_failed_resume_falls_back_to_plain_idle_when_the_flag_is_rejected() {
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-failed-wake-fallback");
    let (base, requests) = canned_server_recording(vec![
        (200, REPLY_OK.to_string()),
        (
            400,
            r#"{"error":{"message":"invalid kind","code":-32600,"data":{"code":"BAD_REQUEST","httpStatus":400}}}"#
                .to_string(),
        ),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    fail_wake("sess-1", "Couldn't resume this session: boom", &host.deps);
    assert_eq!(procedures(&requests), vec!["sessions.reply", "sessions.report", "sessions.report"]);
    let requests = requests.lock().unwrap();
    assert!(requests[2].contains(r#""status":"idle""#), "{}", requests[2]);
    assert!(!requests[2].contains("start_failed"), "{}", requests[2]);
}

/// #FEED-183 (review): a switch whose resume fails to spawn is replied
/// ONCE and flagged `start_failed` (`spawn` → [`fail_wake`]); the error
/// it returns is only logged by its callers ([`execute`] here), never
/// replied again, and the same messages are not explained twice.
#[test]
fn a_failed_switch_resume_replies_once() {
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-switch-fails");
    let (base, requests) = canned_server_recording(vec![
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        (200, REPLY_OK.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let mut host = host(&base, &dir.0, |_| {});
    host.deps.launch = Arc::new(|_prepared: crate::PreparedLaunch| Err("engine refused to start".to_string()));
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let launched = WorkItem { effort: Some("low".to_string()), ..session("sess-1", "idle", DEV, "t") };
    let old = Arc::new(FakeEngine::default());
    host.deps.live.insert_for("sess-1", old.clone(), None, Some(String::new()));
    host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&launched, Some(Vec::new()))));
    let row = WorkItem { effort: Some("high".to_string()), ..launched.clone() };
    let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
    let action = PickupAction::Switch { session: row, account: String::new(), messages: pending.clone() };
    let err = execute(&action, &host.deps).unwrap_err();
    assert!(err.contains("engine refused to start"), "{err}");
    assert_eq!(
        procedures(&requests),
        vec!["sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch", "sessions.reply", "sessions.report"]
    );
    let requests = requests.lock().unwrap();
    assert!(requests[4].contains(r#""kind":"start_failed""#), "{}", requests[4]);
    let pending: Vec<&WorkMessage> = pending.iter().collect();
    assert!(host.deps.live.refused_before("sess-1", &pending), "explained once");
}

/// #FEED-183 (review): a report that may have LANDED (a 5xx, the
/// network gone, a timeout) is never followed by a plain idle, which
/// would clear the `start_failed` flag it set; only a 400 rejection of
/// the kind falls back.
#[test]
fn a_failed_resume_never_idles_over_a_report_that_may_have_landed() {
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-failed-wake-landed");
    // A 5xx.
    let (base, requests) = canned_server_recording(vec![
        (200, REPLY_OK.to_string()),
        (502, "bad gateway".to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let first = host(&base, &dir.0, |_| {});
    fail_wake("sess-1", "Couldn't resume this session: boom", &first.deps);
    assert_eq!(procedures(&requests), vec!["sessions.reply", "sessions.report"]);
    // The network gone after the reply (nothing listens any more).
    let (base, requests) = canned_server_recording(vec![(200, REPLY_OK.to_string())]);
    let gone = host(&base, &dir.0, |_| {});
    fail_wake("sess-1", "Couldn't resume this session: boom", &gone.deps);
    assert_eq!(procedures(&requests), vec!["sessions.reply"]);
    assert!(!start_failed_rejected(&WorkError::Transport { message: "timed out".to_string(), offline: false }));
    assert!(!start_failed_rejected(&WorkError::Http { status: 500, message: String::new() }));
    assert!(start_failed_rejected(&WorkError::Http { status: 400, message: String::new() }));
}

#[test]
fn a_disabled_launch_replies_the_reason_and_ends_the_chat() {
    // Serialised with the tests that install a seal service, so the reply stays plain.
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-disabled");
    let (base, requests) = canned_server_recording(vec![
        (200, CLAIM_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, REPLY_OK.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |coding| coding.acp_available = false);
    let row = session("sess-1", "queued", DEV, "t");

    let LaunchQueued::Disabled { reason } = launch_queued(&row, &host.deps).unwrap() else {
        panic!("expected a refusal");
    };
    assert!(reason.contains("cannot run a session"), "{reason}");
    assert_eq!(
        procedures(&requests),
        vec!["sessions.claim", "sessions.brief", "sessions.reply", "sessions.report"]
    );
    let requests = requests.lock().unwrap();
    assert!(requests[2].contains(&reason), "{}", requests[2]);
    assert!(requests[3].ends_with(r#"{"sessionId":"sess-1","status":"ended","midTurn":false}"#), "{}", requests[3]);
    drop(requests);
    assert!(host.spawned.lock().unwrap().is_empty());
    assert!(!host.deps.live.contains_live("sess-1"));
}

#[test]
fn a_disabled_agent_launch_idles_the_agent() {
    let dir = temp_dir("pickup-disabled-agent");
    let (base, requests) = canned_server_recording(vec![
        (200, CLAIM_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, REPLY_OK.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |coding| coding.acp_available = false);
    let row = agent("agent-1", "queued");
    assert!(matches!(launch_queued(&row, &host.deps).unwrap(), LaunchQueued::Disabled { .. }));
    let requests = requests.lock().unwrap();
    assert!(requests[3].ends_with(r#"{"sessionId":"agent-1","status":"idle","busy":false,"deviceId":"dev-1"}"#), "{}", requests[3]);
}

#[test]
fn messages_to_a_live_session_are_handed_once_oldest_first() {
    let dir = temp_dir("pickup-deliver");
    let host = host(&canned_server(vec![]), &dir.0, |_| {});
    host.deps.live.insert("s1", host.engine.clone(), None);
    let rows = vec![
        message("m2", "s1", "2026-10-02T00:00:02Z"),
        message("m1", "s1", "2026-10-02T00:00:01Z"),
        consumed(message("m0", "s1", "2026-10-02T00:00:00Z")),
        message("x1", "s9", "2026-10-02T00:00:00Z"),
    ];
    assert_eq!(deliver_messages("s1", &rows, &host.deps).unwrap(), vec!["m1", "m2"]);
    assert_eq!(
        *host.engine.delivered.lock().unwrap(),
        vec![
            ("m1".to_string(), "body of m1".to_string()),
            ("m2".to_string(), "body of m2".to_string()),
        ]
    );
    assert!(deliver_messages("s1", &rows, &host.deps).unwrap().is_empty());
    assert_eq!(host.engine.delivered_ids(), vec!["m1", "m2"]);
    assert_eq!(host.deps.live.live_views()["s1"].handed.len(), 2);
}

/// EXP-1896: only a person's row is handed as the person's. A child's
/// report and a system wake are turns too, but they answer no Esc.
#[test]
fn only_a_persons_row_is_handed_as_the_persons() {
    let dir = temp_dir("pickup-deliver-author");
    let host = host(&canned_server(vec![]), &dir.0, |_| {});
    host.deps.live.insert("s1", host.engine.clone(), None);
    let wake = WorkMessage {
        author_kind: Some("system".to_string()),
        author_session_id: Some("child-1".to_string()),
        ..message("w1", "s1", "2026-10-02T00:00:02Z")
    };
    // #FEED-298: a schedule tick, authored as the member by the server
    // (so every device delivers it), is no person's turn either.
    let tick = WorkMessage {
        body: Some("Schedule `0 * * * *` fired.".to_string()),
        card: Some(serde_json::json!({"kind": "event", "event": "trigger_fired", "triggerId": "t1", "name": null})),
        ..message("t1", "s1", "2026-10-02T00:00:05Z")
    };
    let rows = vec![
        report("r1", "s1", "child-1", "done"),
        wake,
        tick,
        own(message("m1", "s1", "2026-10-02T00:00:09Z")),
    ];
    assert_eq!(deliver_messages("s1", &rows, &host.deps).unwrap(), vec!["w1", "r1", "t1", "m1"]);
    assert_eq!(host.engine.delivered_ids(), vec!["w1", "r1", "t1", "m1"]);
    assert_eq!(*host.engine.wakes.lock().unwrap(), vec!["w1", "r1", "t1"]);
}

/// #EXP-2804: a teammate's message in a shared session is answered, but
/// it is not this device's person's: no Esc answer, no carried yes.
#[test]
fn a_teammates_row_is_not_handed_as_the_persons() {
    let dir = temp_dir("pickup-deliver-teammate");
    let host = host(&canned_server(vec![]), &dir.0, |_| {});
    host.deps.live.insert("s1", host.engine.clone(), None);
    let teammate = WorkMessage { author_id: Some("u-mira".to_string()), ..message("m1", "s1", "2026-10-02T00:00:02Z") };
    let nobody = WorkMessage { author_id: None, ..message("m2", "s1", "2026-10-02T00:00:03Z") };
    let own = own(message("m3", "s1", "2026-10-02T00:00:04Z"));
    assert_eq!(deliver_messages("s1", &[teammate, nobody, own], &host.deps).unwrap(), vec!["m1", "m2", "m3"]);
    assert_eq!(*host.engine.wakes.lock().unwrap(), vec!["m1", "m2"], "only the device's own member's row is the person's");
    assert!(is_own_member("u-own", Some("u-own")));
    assert!(!is_own_member("u-own", Some("u-mira")));
    assert!(!is_own_member("", Some("")));
    assert!(!is_own_member("u-own", None));
}

/// #FEED-237: the pickup acks each person message it RECEIVED once
/// (`sessions.delivered`): a second pass, a FEED-229 re-delivery of a
/// stranded one and a non-person input ack nothing more.
#[test]
fn received_messages_are_acked_delivered_once() {
    let dir = temp_dir("pickup-delivered-ack");
    let host = host(&canned_server(vec![]), &dir.0, |_| {});
    host.deps.live.insert("s1", host.engine.clone(), None);
    let report = WorkMessage {
        author_kind: Some("agent".to_string()),
        author_session_id: Some("child-1".to_string()),
        ..message("r1", "s1", "2026-10-02T00:00:03Z")
    };
    let rows = vec![
        message("m2", "s1", "2026-10-02T00:00:02Z"),
        message("m1", "s1", "2026-10-02T00:00:01Z"),
        consumed(message("m0", "s1", "2026-10-02T00:00:00Z")),
        report,
    ];
    deliver_messages("s1", &rows, &host.deps).unwrap();
    assert_eq!(*host.acks.lock().unwrap(), vec![("s1".to_string(), vec!["m1".to_string(), "m2".to_string()])]);
    // The next pass hands nothing new: no ack.
    deliver_messages("s1", &rows, &host.deps).unwrap();
    // FEED-229: m1 revoked and handed again: received already.
    host.deps.live.forget_handed("s1", "m1");
    assert_eq!(deliver_messages("s1", &rows, &host.deps).unwrap(), vec!["m1"]);
    assert_eq!(host.acks.lock().unwrap().len(), 1, "{:?}", host.acks.lock().unwrap());
    // A new message acks alone.
    let mut more = rows.clone();
    more.push(message("m3", "s1", "2026-10-02T00:00:04Z"));
    deliver_messages("s1", &more, &host.deps).unwrap();
    assert_eq!(host.acks.lock().unwrap()[1], ("s1".to_string(), vec!["m3".to_string()]));
    // Consumed ids leave the bookkeeping.
    host.deps.live.settle_handed(&more.iter().cloned().map(consumed).collect::<Vec<_>>());
    assert!(locked(&host.deps.live.acked).is_empty());
}

/// #FEED-237: without a sink the ack is `sessions.delivered` on the wire.
#[test]
fn the_delivered_ack_goes_to_the_server() {
    let dir = temp_dir("pickup-delivered-wire");
    let (base, requests) = canned_server_recording(vec![(200, CLAIM_OK.to_string())]);
    let host = host(&base, &dir.0, |_| {});
    host.deps.live.set_delivered_sink(None);
    host.deps.live.insert("s1", host.engine.clone(), None);
    deliver_messages("s1", &[message("m1", "s1", "2026-10-02T00:00:01Z")], &host.deps).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while requests.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(procedures(&requests), vec!["sessions.delivered"]);
    let request = requests.lock().unwrap()[0].clone();
    assert!(request.ends_with(r#"{"sessionId":"s1","messageIds":["m1"]}"#), "{request}");
}

fn record(data_dir: &Path, session_id: &str) -> RunRecord {
    let cwd = data_dir.join("scratch").join(session_id);
    std::fs::create_dir_all(&cwd).unwrap();
    RunRecord {
        session_id: session_id.to_string(),
        account_id: "acct".to_string(),
        agent: CodingAgent::Claude,
        kind: RunKind::Thread,
        team_id: "team-1".to_string(),
        issues: vec!["EXP-42".to_string()],
        title: None,
        cwd,
        clone: None,
        repo: None,
        repository_id: None,
        branch: None,
        base_branch: None,
        claude_session_id: None,
        codex_originator: None,
        model: String::new(),
        effort: String::new(),
        transport: Some(crate::launcher::ACP_TRANSPORT.to_string()),
        acp_session_id: None,
        agent_native_session_id: None,
        acp_child_pid: None,
        host_pid: None,
        recorded_at: crate::run_registry::now_secs(),
        extra: Default::default(),
    }
}

#[test]
fn a_message_to_an_engineless_session_resumes_it_from_its_record() {
    let dir = temp_dir("pickup-resume");
    let (base, requests) = canned_server_recording(vec![
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let rows = vec![
        message("m2", "sess-1", "2026-10-02T00:00:02Z"),
        message("m1", "sess-1", "2026-10-02T00:00:01Z"),
    ];

    assert_eq!(deliver_messages("sess-1", &rows, &host.deps).unwrap(), vec!["m1", "m2"]);
    assert_eq!(procedures(&requests), vec!["sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch"]);
    let spawned = host.spawned.lock().unwrap().clone();
    assert_eq!(spawned.len(), 1);
    assert_eq!(spawned[0].session_id, "sess-1", "the SAME row");
    assert_eq!(spawned[0].seed_message_id.as_deref(), Some("m1"));
    let prompt = spawned[0].prompt.clone().unwrap();
    assert!(prompt.ends_with("body of m1"), "{prompt}");
    // The seed turn IS m1; m2 rides the live engine.
    assert_eq!(host.engine.delivered_ids(), vec!["m2"]);
    assert!(host.deps.live.contains_live("sess-1"));
    assert_eq!(
        host.deps.live.live_views()["sess-1"].handed,
        HashSet::from(["m1".to_string(), "m2".to_string()])
    );
}

#[test]
fn a_done_engine_is_replaced_by_a_resume() {
    let dir = temp_dir("pickup-resume-done");
    let base = canned_server(vec![(200, BRIEF_OK.to_string()), (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let exited = Arc::new(FakeEngine::default());
    exited.done.store(true, Ordering::SeqCst);
    host.deps.live.insert("sess-1", exited.clone(), None);
    let rows = vec![message("m1", "sess-1", "t")];
    assert_eq!(deliver_messages("sess-1", &rows, &host.deps).unwrap(), vec!["m1"]);
    assert!(exited.delivered_ids().is_empty());
    assert_eq!(host.spawned.lock().unwrap().len(), 1);
}

#[test]
fn a_known_row_with_no_record_starts_afresh_and_delivers_after_the_brief() {
    let dir = temp_dir("pickup-resume-fresh");
    let base = canned_server(vec![(200, BRIEF_OK.to_string()), (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let host = host(&base, &dir.0, |_| {});
    let row = session("sess-1", "idle", DEV, "t");
    let rows = vec![message("m1", "sess-1", "t")];
    assert!(deliver_messages("sess-1", &rows, &host.deps).is_err(), "no row, no record");
    assert_eq!(resume_session(&row, &rows, &host.deps).unwrap(), vec!["m1"]);
    let spawned = host.spawned.lock().unwrap().clone();
    assert_eq!(spawned[0].prompt.as_deref(), Some("Review the login page."));
    assert_eq!(spawned[0].seed_message_id, None);
    assert_eq!(host.engine.delivered_ids(), vec!["m1"]);
}

// ---- #EXP-1383: `/new` on an agent's conversation restarts the engine ----

fn new_command(id: &str, session_id: &str, created_at: &str) -> WorkMessage {
    WorkMessage { body: Some(" /new ".to_string()), ..message(id, session_id, created_at) }
}

/// A live agent root whose row asks for a between-turn restart: its
/// `/new` alone is no turn a reconfigure could carry (the switch keeps
/// it pending, so planning one looped on `AlreadyOn`), it is delivered;
/// a message before it still carries the reconfigure.
#[test]
fn an_agent_new_is_delivered_not_planned_as_a_reconfigure() {
    let launched = WorkItem { agent_id: Some("ag-1".to_string()), ..session("sess-1", "idle", DEV, "t") };
    let row = WorkItem { effort: Some("high".to_string()), ..launched.clone() };
    let view = LiveView { options: Some(LaunchedOptions::of(&launched, Some(Vec::new()))), ..LiveView::default() };
    let alone = Pass::new(vec![row.clone()], vec![new_command("n1", "sess-1", "t1")]).live("sess-1", view.clone()).run();
    assert!(matches!(alone.as_slice(), [PickupAction::Deliver { .. }]), "{alone:?}");
    let behind = Pass::new(vec![row], vec![message("m1", "sess-1", "t1"), new_command("n1", "sess-1", "t2")])
        .live("sess-1", view)
        .run();
    assert!(matches!(behind.as_slice(), [PickupAction::Switch { account, .. }] if account.is_empty()), "{behind:?}");
}

/// An agent root's run record (kind `agent`) with an old conversation
/// on it, and its team's agent key already minted.
fn agent_record(host: &Host, dir: &Path, session_id: &str) {
    let mut record = record(dir, session_id);
    record.kind = RunKind::Agent;
    record.acp_session_id = Some("acp-old".to_string());
    record.agent_native_session_id = Some("claude-old".to_string());
    record.claude_session_id = Some("claude-old".to_string());
    crate::run_registry::record(dir, record);
    host.deps
        .coding
        .token_store
        .set("acct", api::token_store::SecretKind::AgentTeamKey("team-1".to_string()), "expu_team")
        .unwrap();
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn only_a_persons_exact_new_is_the_command() {
    assert!(is_new_conversation(&new_command("n", "s", "t")));
    assert!(!is_new_conversation(&message("m", "s", "t")));
    let longer = WorkMessage { body: Some("/new please".to_string()), ..message("m", "s", "t") };
    assert!(!is_new_conversation(&longer));
    let agents = WorkMessage { author_kind: Some("agent".to_string()), ..new_command("n", "s", "t") };
    assert!(!is_new_conversation(&agents));
}

/// The agent's live, idle engine is SUSPENDED (the row idles, never
/// ends), the same row launches fresh off the brief just fetched — no
/// seed turn, no reopen of the old conversation, its ids gone from the
/// record — the `/new` row is consumed by the pickup (never sent), and
/// what came after it goes to the NEW engine.
#[test]
fn an_agents_new_restarts_its_idle_engine_fresh() {
    // #EXP-2673: a launch's once-per-process setup (the login shell's PATH,
    // the Express prompt layer: seconds of CPU on a loaded runner) is not
    // what this test waits for; done first, the waits below see only the
    // restart.
    let _ = eagent::spawn::login_path();
    let _ = crate::skill::express_layer();
    let dir = temp_dir("pickup-new-restart");
    let (base, requests) = canned_server_recording(vec![
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        (200, CONSUME_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    agent_record(&host, &dir.0, "agent-1");
    let old = Arc::new(FakeEngine::default());
    host.deps.live.insert("agent-1", old.clone(), None);
    let rows = vec![
        new_command("n1", "agent-1", "2026-10-24T10:00:01Z"),
        message("m2", "agent-1", "2026-10-24T10:00:02Z"),
    ];

    assert!(deliver_messages("agent-1", &rows, &host.deps).unwrap().is_empty());
    wait_until("the fresh launch", || !host.spawned.lock().unwrap().is_empty());
    wait_until("the /new consume", || procedures(&requests).len() == 4);
    assert_eq!(*old.killed.lock().unwrap(), Some("suspended"), "the process stops, the session stays");
    assert!(old.delivered_ids().is_empty(), "the old conversation hears nothing");
    let spawned = host.spawned.lock().unwrap().clone();
    assert_eq!(
        spawned,
        vec![Spawned { session_id: "agent-1".to_string(), prompt: None, seed_message_id: None, start_note: None }]
    );
    assert_eq!(
        procedures(&requests),
        vec!["sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch", "sessions.consume"]
    );
    assert!(requests.lock().unwrap()[3].ends_with(r#"{"sessionId":"agent-1","messageIds":["n1"]}"#));
    assert!(!requests.lock().unwrap().iter().any(|r| r.contains(r#""status":"ended""#)));
    let record = crate::run_registry::get(&dir.0, "agent-1").unwrap();
    assert_eq!((record.acp_session_id, record.agent_native_session_id, record.claude_session_id), (None, None, None));
    wait_until("the message after /new", || host.engine.delivered_ids() == vec!["m2"]);
    assert!(host.deps.live.contains_live("agent-1"));
    // A later pass hands nothing twice (the /new is being consumed).
    assert!(deliver_messages("agent-1", &rows, &host.deps).unwrap().is_empty());
    assert_eq!(host.engine.delivered_ids(), vec!["m2"]);
}

/// The restart waits for the agent to be between turns with nothing
/// queued: what came BEFORE the `/new` is handed as ever, the `/new` and
/// what follows it stay pending.
#[test]
fn an_agents_new_waits_for_the_turn_and_the_queue() {
    let dir = temp_dir("pickup-new-wait");
    let (base, requests) = canned_server_recording(vec![]);
    let host = host(&base, &dir.0, |_| {});
    agent_record(&host, &dir.0, "agent-1");
    host.engine.working.store(true, Ordering::SeqCst);
    host.deps.live.insert("agent-1", host.engine.clone(), None);
    let rows = vec![
        message("m1", "agent-1", "2026-10-24T10:00:01Z"),
        new_command("n2", "agent-1", "2026-10-24T10:00:02Z"),
        message("m3", "agent-1", "2026-10-24T10:00:03Z"),
    ];
    assert_eq!(deliver_messages("agent-1", &rows, &host.deps).unwrap(), vec!["m1"]);
    // Mid-turn: nothing more.
    assert!(deliver_messages("agent-1", &rows, &host.deps).unwrap().is_empty());
    // Between turns but m1 not consumed yet: still waiting.
    host.engine.working.store(false, Ordering::SeqCst);
    assert!(deliver_messages("agent-1", &rows, &host.deps).unwrap().is_empty());
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(*host.engine.killed.lock().unwrap(), None);
    assert_eq!(host.engine.delivered_ids(), vec!["m1"]);
    assert!(requests.lock().unwrap().is_empty());
}

/// A chat (and a child of an agent's tree: a chat run) keeps the
/// in-process `/new`: the engine gets the line.
#[test]
fn a_chats_new_stays_in_process() {
    let dir = temp_dir("pickup-new-chat");
    let host = host(&canned_server(vec![]), &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    host.deps.live.insert("sess-1", host.engine.clone(), None);
    let rows = vec![new_command("n1", "sess-1", "t")];
    assert_eq!(deliver_messages("sess-1", &rows, &host.deps).unwrap(), vec!["n1"]);
    assert_eq!(host.engine.delivered_ids(), vec!["n1"]);
    assert_eq!(*host.engine.killed.lock().unwrap(), None);
}

/// A `/new` waking an agent with NO engine here starts it fresh too
/// (never a native reopen with the line as its prompt).
#[test]
fn a_new_waking_an_engineless_agent_starts_it_fresh() {
    let dir = temp_dir("pickup-new-wake");
    let (base, requests) = canned_server_recording(vec![
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        (200, CONSUME_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    agent_record(&host, &dir.0, "agent-1");
    let row = agent("agent-1", "idle");
    let rows = vec![new_command("n1", "agent-1", "t")];
    assert_eq!(resume_session(&row, &rows, &host.deps).unwrap(), vec!["n1"]);
    let spawned = host.spawned.lock().unwrap().clone();
    assert_eq!(spawned[0].prompt, None);
    assert_eq!(spawned[0].seed_message_id, None);
    assert!(host.engine.delivered_ids().is_empty());
    wait_until("the /new consume", || procedures(&requests).len() == 4);
    assert_eq!(crate::run_registry::get(&dir.0, "agent-1").unwrap().acp_session_id, None);
}

/// A switch hands an agent nothing from its `/new` on: the restart is
/// the next pass's.
#[test]
fn a_switch_leaves_an_agents_new_pending() {
    let dir = temp_dir("pickup-new-switch");
    let host = host(&canned_server(vec![]), &dir.0, |_| {});
    agent_record(&host, &dir.0, "agent-1");
    host.deps.live.insert_for("agent-1", host.engine.clone(), None, Some(String::new()));
    let row = agent("agent-1", "idle");
    let rows = vec![new_command("n1", "agent-1", "t"), message("m2", "agent-1", "u")];
    // The row's own login: nothing moves, the pending messages are
    // handed — but never the `/new` or what follows it.
    let _ = switch_session(&row, "", None, &rows, &host.deps);
    assert!(host.engine.delivered_ids().is_empty(), "{:?}", host.engine.delivered_ids());
}

#[test]
fn a_refused_wake_is_explained_once_and_retried_on_a_new_message() {
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-resume-refused");
    let (base, requests) = canned_server_recording(vec![
        (200, BRIEF_OK.to_string()),
        (200, REPLY_OK.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |coding| coding.acp_available = false);
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let rows = vec![message("m1", "sess-1", "t")];
    // #EXP-2081: a cause that can pass by itself is an error to the
    // host (its timer retries); the same set then waits out its backoff.
    assert!(matches!(deliver_messages("sess-1", &rows, &host.deps), Err(WakeError::Other(_))));
    assert_eq!(deliver_messages("sess-1", &rows, &host.deps), Err(WakeError::Backoff));
    assert_eq!(
        procedures(&requests),
        vec!["sessions.brief", "sessions.reply", "sessions.report"]
    );
    let report = requests.lock().unwrap()[2].clone();
    assert!(report.ends_with(r#"{"sessionId":"sess-1","status":"idle","busy":false,"deviceId":"dev-1"}"#), "a wake never ends: {report}");
    // The claim was released with the refusal.
    assert!(ClaimLock::try_acquire(&dir.0, "sess-1").unwrap().is_some());
    // A NEW message tries again (the canned server is spent, so the
    // brief fails — proof a request went out).
    let more = vec![message("m1", "sess-1", "t"), message("m2", "sess-1", "u")];
    assert!(deliver_messages("sess-1", &more, &host.deps).is_err());
}

#[test]
fn execute_revokes_answers_and_kills_on_the_live_engine() {
    let dir = temp_dir("pickup-execute");
    let host = host(&canned_server(vec![]), &dir.0, |_| {});
    host.engine.cards.lock().unwrap().insert("c1".to_string(), "q-1".to_string());
    let claim = ClaimLock::try_acquire(&dir.0, "s1").unwrap();
    host.deps.live.insert("s1", host.engine.clone(), claim);
    host.deps.live.mark_handed("s1", &["m1".to_string()]);

    execute(
        &PickupAction::Revoke { session_id: "s1".to_string(), message_id: "m1".to_string() },
        &host.deps,
    )
    .unwrap();
    assert_eq!(*host.engine.unqueued.lock().unwrap(), vec!["m1"]);
    assert!(host.deps.live.live_views()["s1"].handed.is_empty());

    let answer = serde_json::json!({"kind": "question", "questionId": "q-1", "answer": "a"});
    execute(
        &PickupAction::Answer {
            session_id: "s1".to_string(),
            message_id: "c1".to_string(),
            question_id: "q-1".to_string(),
            card: answer.clone(),
        },
        &host.deps,
    )
    .unwrap();
    assert_eq!(*host.engine.answers.lock().unwrap(), vec![("q-1".to_string(), answer)]);
    assert!(host.deps.live.live_views()["s1"].open_cards.is_empty(), "answered once");

    execute(&PickupAction::Kill { session_id: "s1".to_string() }, &host.deps).unwrap();
    assert_eq!(*host.engine.killed.lock().unwrap(), Some(KILL_OUTCOME));
    assert!(host.deps.live.session_ids().is_empty());
    assert!(ClaimLock::try_acquire(&dir.0, "s1").unwrap().is_some());
}

// ---- EXP-1292 fix pass: start messages, transient failures, refusals ----

const CONSUME_OK: &str = r#"{"result":{"data":{"txid":"3"}}}"#;
const BRIEF_REQUEST: &str = r###"{"result":{"data":{"brief":"## Request\n\nMake login faster.\n\n## Issues\n\n- EXP-12 Login is slow","teamPrompt":null,"agentInstructions":null,"parentBranch":null}}}"###;

fn wait_for(requests: &Mutex<Vec<String>>, procedure: &str) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if procedures(requests).iter().any(|p| p == procedure) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    false
}

/// EXP-1292: `sessions.claim` consumes the start's own message (the
/// brief's Request carries it), so a fresh launch just delivers what is
/// still pending — no device-side matching, no consume of its own.
#[test]
fn a_fresh_launch_delivers_what_the_claim_left_pending() {
    let dir = temp_dir("pickup-seed");
    let (base, requests) = canned_server_recording(vec![
        (200, CLAIM_OK.to_string()),
        (200, BRIEF_REQUEST.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let row = session("sess-1", "queued", DEV, "2026-10-01T00:00:00Z");
    assert!(matches!(launch_queued(&row, &host.deps).unwrap(), LaunchQueued::Launched { .. }));
    // The brief named the issue before the shapes did.
    let record = crate::run_registry::get(&dir.0, "sess-1").expect("record");
    assert_eq!(record.issues, vec!["EXP-12".to_string()]);

    let start = WorkMessage {
        body: Some("Make login faster.".to_string()),
        ..consumed(message("m1", "sess-1", "2026-10-02T00:00:01Z"))
    };
    let rows = vec![start, message("m2", "sess-1", "2026-10-02T00:00:02Z")];
    assert_eq!(deliver_messages("sess-1", &rows, &host.deps).unwrap(), vec!["m2"]);
    assert_eq!(host.engine.delivered_ids(), vec!["m2"]);
    assert!(!procedures(&requests).iter().any(|p| p == "sessions.consume"));
    // Handed: the next pass delivers nothing again.
    assert!(deliver_messages("sess-1", &rows, &host.deps).unwrap().is_empty());
}

/// A transient brief failure after the claim never ends the chat: the
/// row stays this host's to retry even though it reads `running`.
#[test]
fn a_transient_failure_after_the_claim_is_retried_not_ended() {
    let dir = temp_dir("pickup-transient");
    let (base, requests) = canned_server_recording(vec![
        (200, CLAIM_OK.to_string()),
        (502, r#"{"error":{"message":"bad gateway"}}"#.to_string()),
        (200, CLAIM_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let row = session("sess-1", "queued", DEV, "t");
    assert!(launch_queued(&row, &host.deps).is_err());
    assert_eq!(procedures(&requests), vec!["sessions.claim", "sessions.brief"]);

    let running = session("sess-1", "running", DEV, "t");
    let retries = host.deps.live.retry_launches(DEV, std::slice::from_ref(&running), &HashSet::new());
    assert_eq!(retries, vec![PickupAction::Launch { session: running.clone() }]);
    assert!(matches!(launch_queued(&running, &host.deps).unwrap(), LaunchQueued::Launched { .. }));
    assert!(host
        .deps
        .live
        .retry_launches(DEV, std::slice::from_ref(&running), &HashSet::new())
        .is_empty());
    // An ordinary running row was never this host's to relaunch.
    let other = session("sess-2", "running", DEV, "t");
    assert!(host.deps.live.retry_launches(DEV, &[other], &HashSet::new()).is_empty());
}

/// A refusal the person must hear (a session limit) is replied once and
/// not re-claimed until the row changes.
#[test]
fn a_claim_refused_for_a_limit_is_explained_once() {
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-claim-limit");
    let (base, requests) = canned_server_recording(vec![
        (
            412,
            r#"{"error":{"message":"Session limit reached","code":-32012,"data":{"code":"PRECONDITION_FAILED","httpStatus":412}}}"#
                .to_string(),
        ),
        (200, REPLY_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let row = session("sess-1", "queued", DEV, "t");
    for _ in 0..2 {
        assert!(matches!(
            launch_queued(&row, &host.deps).unwrap(),
            LaunchQueued::Skipped { reason: "claim refused" }
        ));
    }
    assert_eq!(procedures(&requests), vec!["sessions.claim", "sessions.reply"]);
    assert!(requests.lock().unwrap()[1].contains("Session limit reached"));
}

/// A message the previous engine handed over but could not report
/// consumed before it ended is consumed on the next wake, never handed
/// to the agent twice; the record forgets it once the consume landed.
#[test]
fn an_owed_consume_is_settled_not_redelivered() {
    let dir = temp_dir("pickup-owed");
    let (base, requests) = canned_server_recording(vec![
        (200, CONSUME_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let mut owed = record(&dir.0, "sess-1");
    owed.set_pending_consumes(&["m1".to_string()]);
    crate::run_registry::record(&dir.0, owed);

    let only_owed = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
    assert_eq!(deliver_messages("sess-1", &only_owed, &host.deps).unwrap(), vec!["m1"]);
    assert!(host.spawned.lock().unwrap().is_empty(), "nothing to wake for");
    assert!(wait_for(&requests, "sessions.consume"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while crate::run_registry::get(&dir.0, "sess-1").is_some_and(|r| !r.pending_consumes().is_empty())
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(crate::run_registry::get(&dir.0, "sess-1").unwrap().pending_consumes().is_empty());

    // A newer message wakes the session with ITS text.
    let rows = vec![
        message("m1", "sess-1", "2026-10-02T00:00:01Z"),
        message("m2", "sess-1", "2026-10-02T00:00:02Z"),
    ];
    assert_eq!(deliver_messages("sess-1", &rows, &host.deps).unwrap(), vec!["m2"]);
    assert_eq!(host.spawned.lock().unwrap()[0].seed_message_id.as_deref(), Some("m2"));
}

// ---- EXP-849: the account switch ----

fn on_account(mut row: WorkItem, account: &str) -> WorkItem {
    row.account = Some(account.to_string());
    row
}

fn honoring(account: &str) -> LiveView {
    LiveView { row_account: Some(account.to_string()), ..LiveView::default() }
}

/// A live session whose row's account moved past the one its engine
/// honors switches — its pending messages ride the switch instead of a
/// delivery. The same account, no account and an unknown honor do not.
#[test]
fn a_row_whose_account_moved_plans_a_switch_instead_of_deliveries() {
    let moved = on_account(session("s1", "idle", DEV, "2026-10-01T00:00:00Z"), "bbbb");
    let same = on_account(session("s2", "idle", DEV, "2026-10-01T00:00:01Z"), "aaaa");
    let cleared = session("s3", "idle", DEV, "2026-10-01T00:00:02Z");
    let unknown = on_account(session("s4", "idle", DEV, "2026-10-01T00:00:03Z"), "bbbb");
    let pending = message("m1", "s1", "2026-10-02T00:00:00Z");
    let pass = Pass::new(
        vec![moved.clone(), same, cleared, unknown],
        vec![pending.clone(), message("m2", "s2", "2026-10-02T00:00:00Z")],
    )
    .live("s1", honoring("aaaa"))
    .live("s2", honoring("aaaa"))
    .live("s3", honoring("aaaa"))
    .live("s4", LiveView::default());
    assert_eq!(
        pass.run(),
        vec![
            PickupAction::Switch {
                session: moved,
                account: "bbbb".to_string(),
                messages: vec![pending],
            },
            PickupAction::Deliver {
                session_id: "s2".to_string(),
                messages: vec![message("m2", "s2", "2026-10-02T00:00:00Z")],
            },
        ]
    );
}

/// A fresh launch honors the row's account: the next pass plans
/// nothing for it, a later move of the row plans the switch.
#[test]
fn a_launch_honors_the_rows_account() {
    let dir = temp_dir("pickup-honor");
    let base = canned_server(vec![
        (200, CLAIM_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let row = on_account(session("sess-1", "queued", DEV, "t"), "aaaa");
    assert!(matches!(launch_queued(&row, &host.deps).unwrap(), LaunchQueued::Launched { .. }));
    let views = host.deps.live.live_views();
    assert_eq!(views["sess-1"].row_account.as_deref(), Some("aaaa"));
    let record = crate::run_registry::get(&dir.0, "sess-1").expect("record");
    assert_eq!(record.honored_row_account(), "aaaa");
    // The live entry knows the login the run landed on.
    assert_eq!(views["sess-1"].running_account, record.account());
    let running = on_account(session("sess-1", "running", DEV, "t"), "aaaa");
    let pass = |row: WorkItem, messages: &[WorkMessage]| {
        plan(PickupInput {
            device_id: DEV,
            sessions: std::slice::from_ref(&row),
            messages,
            live: &views,
            in_flight: &HashSet::new(),
            revive_held: &HashSet::new(),
            wall_due: &HashSet::new(),
            moves: &[],
            member_inputs: &MemberInputs::default(),
            sessions_complete: true,
        })
    };
    assert!(pass(running.clone(), &[]).is_empty());
    let moved = on_account(running, "bbbb");
    // An account-only pick of an idle session waits for a turn to carry
    // it: the next message …
    assert!(pass(moved.clone(), &[]).is_empty());
    assert!(matches!(
        pass(moved.clone(), &[message("m1", "sess-1", "t")]).as_slice(),
        [PickupAction::Switch { account, messages, .. }] if account == "bbbb" && messages.len() == 1
    ));
    // … or the usage wall it continues past.
    let walled = WorkItem { blocked: Some(serde_json::json!({"kind": "rate_limit"})), ..moved.clone() };
    assert!(matches!(
        pass(walled, &[]).as_slice(),
        [PickupAction::Switch { account, messages, .. }] if account == "bbbb" && messages.is_empty()
    ));
    let cleared = WorkItem { blocked: Some(serde_json::Value::Null), ..moved };
    assert!(pass(cleared, &[]).is_empty());
}

/// MEDIUM 2: the row coming back naming the login the engine already
/// runs on (the device's own `sessions.report{account}` after a start
/// pick or a rotation) is planned at once — the switch finds it
/// AlreadyOn and only honors it, so a later pick of the old login is
/// a real move; the stale row before the report lands moves nothing.
#[test]
fn the_devices_own_account_report_is_honored_not_moved() {
    let view = LiveView {
        row_account: Some("aaaa".to_string()),
        running_account: Some("bbbb".to_string()),
        ..LiveView::default()
    };
    let stale = on_account(session("s1", "idle", DEV, "t"), "aaaa");
    assert!(Pass::new(vec![stale], vec![]).live("s1", view.clone()).run().is_empty());
    let reported = on_account(session("s1", "idle", DEV, "t"), "bbbb");
    assert!(matches!(
        Pass::new(vec![reported], vec![]).live("s1", view).run().as_slice(),
        [PickupAction::Switch { account, .. }] if account == "bbbb"
    ));
}

/// THE switch: an idle engine is suspended, the SAME row resumed on the
/// target login with the pending message as its seed turn, and the new
/// engine honors the row's account. A busy engine is refused untouched.
#[test]
fn a_switch_suspends_the_idle_engine_and_resumes_on_the_target() {
    let dir = temp_dir("pickup-switch");
    let (base, requests) = canned_server_recording(vec![
        (200, REPORT_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let mut on_a = record(&dir.0, "sess-1");
    on_a.set_account(Some(crate::test_support::TEST_PROFILE));
    crate::run_registry::record(&dir.0, on_a);
    let old = Arc::new(FakeEngine::default());
    host.deps.live.insert_for(
        "sess-1",
        old.clone(),
        None,
        Some(crate::test_support::TEST_PROFILE.to_string()),
    );
    let row = on_account(session("sess-1", "idle", DEV, "t"), &target.id);
    let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];

    old.working.store(true, Ordering::SeqCst);
    assert_eq!(
        switch_session(&row, &target.id, None, &pending, &host.deps),
        Err(SwitchError::Busy)
    );
    assert_eq!(*old.killed.lock().unwrap(), None, "a busy engine is never touched");
    old.working.store(false, Ordering::SeqCst);

    assert_eq!(switch_session(&row, &target.id, None, &pending, &host.deps), Ok(Switched::Moved));
    assert_eq!(*old.killed.lock().unwrap(), Some("suspended"));
    assert_eq!(
        procedures(&requests),
        vec!["sessions.report", "sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch", "sessions.report"]
    );
    // EXP-1281: every client sees the move while it happens (the wall
    // lifted, the cards spinning), and the landed run reports running.
    let shown = requests.lock().unwrap()[0].clone();
    assert!(
        shown.ends_with(r#"{"sessionId":"sess-1","busy":true,"blocked":null}"#),
        "{shown}"
    );
    let running = requests.lock().unwrap()[4].clone();
    assert!(running.ends_with(r#"{"sessionId":"sess-1","status":"running"}"#), "{running}");
    let spawned = host.spawned.lock().unwrap().clone();
    assert_eq!(spawned.len(), 1);
    assert_eq!(spawned[0].session_id, "sess-1", "the SAME row");
    assert_eq!(spawned[0].seed_message_id.as_deref(), Some("m1"));
    let record = crate::run_registry::get(&dir.0, "sess-1").expect("record");
    assert_eq!(record.account().as_deref(), Some(target.id.as_str()));
    assert_eq!(record.honored_row_account(), target.id);
    assert_eq!(host.deps.live.live_views()["sess-1"].row_account.as_deref(), Some(target.id.as_str()));
    // The scratch dir the run lives in survives the switch.
    assert!(record.cwd.is_dir());
}

/// A switch to the login the run is already on just honors the row; one
/// the machine cannot take (codex, a login not set up here) is explained
/// once and the session keeps working on its login.
#[test]
fn a_switch_it_need_not_or_cannot_make_leaves_the_engine_running() {
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-switch-noop");
    let (base, requests) = canned_server_recording(vec![
        (200, REPLY_OK.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let mut on_a = record(&dir.0, "sess-1");
    on_a.set_account(Some("aaaa"));
    on_a.set_honored_row_account(Some("cccc"));
    crate::run_registry::record(&dir.0, on_a);
    host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some(String::new()));

    // AlreadyOn: honored in the live entry AND the record; the messages
    // that rode the switch go to the engine as they are.
    let same = on_account(session("sess-1", "idle", DEV, "t"), "aaaa");
    let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
    assert_eq!(switch_session(&same, "aaaa", None, &pending, &host.deps), Ok(Switched::AlreadyOn));
    assert_eq!(host.deps.live.live_views()["sess-1"].row_account.as_deref(), Some("aaaa"));
    assert_eq!(crate::run_registry::get(&dir.0, "sess-1").unwrap().honored_row_account(), "aaaa");
    assert_eq!(host.engine.delivered_ids(), vec!["m1"]);

    let missing = on_account(session("sess-1", "idle", DEV, "t"), "nope");
    let Ok(Switched::Refused(reason)) = switch_session(&missing, "nope", None, &pending, &host.deps) else {
        panic!("expected a refusal");
    };
    assert!(reason.contains("not set up on this machine"), "{reason}");
    // Said once, then the row is told the login the run keeps.
    assert_eq!(procedures(&requests), vec!["sessions.reply", "sessions.report"]);
    let report = requests.lock().unwrap()[1].clone();
    assert!(report.ends_with(r#"{"sessionId":"sess-1","account":"aaaa"}"#), "{report}");
    assert_eq!(*host.engine.killed.lock().unwrap(), None);
    assert_eq!(host.deps.live.live_views()["sess-1"].row_account.as_deref(), Some("nope"));
    assert_eq!(crate::run_registry::get(&dir.0, "sess-1").unwrap().honored_row_account(), "nope");
    // m1 was handed already: never twice.
    assert_eq!(host.engine.delivered_ids(), vec!["m1"]);
    assert!(host.spawned.lock().unwrap().is_empty());
}

/// BLOCKING 1: a switch the machine cannot make, found on a WAKE (the
/// row moved while no engine ran — an owner's agent login change, a
/// login not set up here), never bricks the session: it wakes on its
/// recorded login, the reason is replied ONCE, the record honors the
/// pick, and the row is told the login the run keeps.
#[test]
fn a_wake_refuses_a_switch_it_cannot_make_once_and_runs_on() {
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-wake-refused");
    let (base, requests) = canned_server_recording(vec![
        (200, BRIEF_OK.to_string()),
        (200, REPLY_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        (200, REPORT_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let mut on_a = record(&dir.0, "sess-1");
    on_a.set_account(Some(crate::test_support::TEST_PROFILE));
    on_a.set_honored_row_account(Some(crate::test_support::TEST_PROFILE));
    crate::run_registry::record(&dir.0, on_a);
    let row = on_account(session("sess-1", "idle", DEV, "t"), "nope");

    let rows = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
    assert_eq!(resume_session(&row, &rows, &host.deps).unwrap(), vec!["m1"]);
    assert_eq!(
        procedures(&requests),
        vec!["sessions.brief", "sessions.reply", "mcpServers.resolveForLaunch", "skills.resolveForLaunch", "sessions.report"]
    );
    let recorded = requests.lock().unwrap().clone();
    assert!(recorded[1].contains("not set up on this machine"), "{}", recorded[1]);
    assert!(
        recorded[4].ends_with(&format!(
            r#"{{"sessionId":"sess-1","account":"{}"}}"#,
            crate::test_support::TEST_PROFILE
        )),
        "{}",
        recorded[4]
    );
    let record = crate::run_registry::get(&dir.0, "sess-1").unwrap();
    assert_eq!(record.account().as_deref(), Some(crate::test_support::TEST_PROFILE));
    assert_eq!(record.honored_row_account(), "nope");
    assert_eq!(host.spawned.lock().unwrap()[0].seed_message_id.as_deref(), Some("m1"));

    // The run exits; the next message wakes the row the report moved —
    // no second reply, no second report, nothing to switch.
    host.engine.done.store(true, Ordering::SeqCst);
    let reported = on_account(row, crate::test_support::TEST_PROFILE);
    let more = vec![message("m2", "sess-1", "2026-10-02T00:00:02Z")];
    assert_eq!(resume_session(&reported, &more, &host.deps).unwrap(), vec!["m2"]);
    assert_eq!(procedures(&requests)[5..], ["sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch"]);
    let record = crate::run_registry::get(&dir.0, "sess-1").unwrap();
    assert_eq!(record.honored_row_account(), crate::test_support::TEST_PROFILE);
    assert_eq!(record.account().as_deref(), Some(crate::test_support::TEST_PROFILE));
}

/// The wake's account decision: a codex run, a login not set up here
/// and the login the run already runs on.
#[test]
fn a_wake_switches_only_where_the_machine_can() {
    let dir = temp_dir("pickup-wake-account");
    let host = host(&canned_server(vec![]), &dir.0, |_| {});
    let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let mut on_a = record(&dir.0, "sess-1");
    on_a.set_account(Some(crate::test_support::TEST_PROFILE));
    on_a.set_honored_row_account(Some("aaaa"));
    assert_eq!(wake_account(Some(&target.id), &on_a, &host.deps), WakeAccount::Switch(target.id.clone()));
    assert_eq!(wake_account(Some("aaaa"), &on_a, &host.deps), WakeAccount::Recorded);
    // The device's own report read back: the login it runs on.
    assert_eq!(
        wake_account(Some(crate::test_support::TEST_PROFILE), &on_a, &host.deps),
        WakeAccount::Recorded
    );
    assert!(matches!(
        wake_account(Some("nope"), &on_a, &host.deps),
        WakeAccount::Refused(reason) if reason.contains("not set up")
    ));
    let mut codex = on_a.clone();
    codex.agent = CodingAgent::Codex;
    assert!(matches!(
        wake_account(Some(&target.id), &codex, &host.deps),
        WakeAccount::Refused(reason) if reason.contains("Only claude")
    ));
}

/// MEDIUM 3: what the suspended engine was handed is never delivered to
/// the new one — handed ids carry over, and the consumes its exit parked
/// in the record are made by the pickup, not re-sent as turns.
#[test]
fn a_switch_never_redelivers_what_the_old_engine_was_handed() {
    let dir = temp_dir("pickup-switch-owed");
    let (base, requests) = canned_server_recording(vec![
        (200, REPORT_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        (200, REPORT_OK.to_string()),
        (200, CONSUME_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let mut on_a = record(&dir.0, "sess-1");
    on_a.set_account(Some(crate::test_support::TEST_PROFILE));
    crate::run_registry::record(&dir.0, on_a);
    let old = Arc::new(OwingEngine { inner: FakeEngine::default(), data_dir: dir.0.clone() });
    host.deps.live.insert_for(
        "sess-1",
        old.clone(),
        None,
        Some(crate::test_support::TEST_PROFILE.to_string()),
    );
    host.deps.live.mark_handed("sess-1", &["m1".to_string()]);
    let row = on_account(session("sess-1", "idle", DEV, "t"), &target.id);
    // m1 was handed (its consume parked on exit), m2 slipped into the
    // outbox too, m3 is new.
    let pending = vec![
        message("m2", "sess-1", "2026-10-02T00:00:02Z"),
        message("m3", "sess-1", "2026-10-02T00:00:03Z"),
    ];
    assert_eq!(switch_session(&row, &target.id, None, &pending, &host.deps), Ok(Switched::Moved));
    let spawned = host.spawned.lock().unwrap().clone();
    assert_eq!(spawned[0].seed_message_id.as_deref(), Some("m3"));
    assert!(host.engine.delivered_ids().is_empty(), "m1/m2 never reach the new engine");
    let handed = host.deps.live.live_views()["sess-1"].handed.clone();
    assert!(handed.contains("m1") && handed.contains("m3"), "{handed:?}");
    assert!(wait_for(&requests, "sessions.consume"));
    let consume = requests.lock().unwrap().last().cloned().unwrap();
    assert!(consume.contains("m1") && consume.contains("m2") && !consume.contains("m3"), "{consume}");
    assert_eq!(
        procedures(&requests),
        vec!["sessions.report", "sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch", "sessions.report", "sessions.consume"]
    );
    // A later pass hands nothing twice.
    let rows = vec![message("m1", "sess-1", "a"), pending[0].clone(), pending[1].clone()];
    assert!(deliver_messages("sess-1", &rows, &host.deps).unwrap().is_empty());
}

/// An engine whose suspend parks two consumes in the run record (the
/// outbox it could not flush) — like a real exit.
struct OwingEngine {
    inner: FakeEngine,
    data_dir: std::path::PathBuf,
}

impl LiveEngine for OwingEngine {
    fn deliver(&self, message_id: String, text: String) {
        self.inner.deliver(message_id, text)
    }
    fn unqueue(&self, message_id: &str) {
        self.inner.unqueue(message_id)
    }
    fn answer_card(&self, question_id: &str, card: &serde_json::Value) {
        self.inner.answer_card(question_id, card)
    }
    fn open_cards(&self) -> HashMap<String, String> {
        self.inner.open_cards()
    }
    fn kill(&self, outcome: &'static str) {
        self.inner.kill(outcome)
    }
    fn is_done(&self) -> bool {
        self.inner.is_done()
    }
    fn is_idle(&self) -> bool {
        self.inner.is_idle()
    }
    fn suspend(&self) {
        crate::run_registry::update(&self.data_dir, "sess-1", |record| {
            record.set_pending_consumes(&["m1".to_string(), "m2".to_string()]);
            true
        });
        self.inner.suspend()
    }
}

/// LOW (c): a resume that fails AFTER the suspend is explained once —
/// the same pending messages never re-post it on a later wake.
#[test]
fn a_switch_whose_resume_fails_is_explained_once() {
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-switch-prepare-fails");
    let (base, requests) = canned_server_recording(vec![
        (200, REPORT_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, REPLY_OK.to_string()),
        (200, REPORT_OK.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |coding| coding.acp_available = false);
    let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let mut on_a = record(&dir.0, "sess-1");
    on_a.set_account(Some(crate::test_support::TEST_PROFILE));
    crate::run_registry::record(&dir.0, on_a);
    host.deps.live.insert_for(
        "sess-1",
        host.engine.clone(),
        None,
        Some(crate::test_support::TEST_PROFILE.to_string()),
    );
    let row = on_account(session("sess-1", "idle", DEV, "t"), &target.id);
    let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
    assert!(matches!(
        switch_session(&row, &target.id, None, &pending, &host.deps),
        Ok(Switched::Refused(_))
    ));
    // EXP-1281: the switching state shown first is cleared last.
    assert_eq!(
        procedures(&requests),
        vec!["sessions.report", "sessions.brief", "sessions.reply", "sessions.report", "sessions.report"]
    );
    let settled = requests.lock().unwrap()[4].clone();
    assert!(settled.ends_with(r#"{"sessionId":"sess-1","busy":false}"#), "{settled}");
    // The wake the next pass plans for the same message stays quiet
    // (#EXP-2081: it waits out its backoff).
    assert_eq!(resume_session(&row, &pending, &host.deps), Err(WakeError::Backoff));
    assert_eq!(requests.lock().unwrap().len(), 5);
}

/// EXP-804: the switching state lifts the row's usage wall (the cards
/// spin while the run moves off the walled login); a switch that leads
/// nowhere puts the wall back with its clear — marked `handled`, so the
/// server counts no new wall — else the run that stays on its login
/// shows no "Usage limit" and its engine's next `blocked` report reads
/// as a brand-new wall (another push, every time).
#[test]
fn a_refused_switch_puts_the_lifted_wall_back() {
    let dir = temp_dir("pickup-switch-walled");
    let (base, requests) = canned_server_recording(vec![
        (200, REPORT_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, REPLY_OK.to_string()),
        (200, REPORT_OK.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |coding| coding.acp_available = false);
    let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let mut on_a = record(&dir.0, "sess-1");
    on_a.set_account(Some(crate::test_support::TEST_PROFILE));
    crate::run_registry::record(&dir.0, on_a);
    host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some(crate::test_support::TEST_PROFILE.to_string()));
    let wall = serde_json::json!({
        "kind": "rate_limit", "agent": "claude", "window": "weekly",
        "resetsAt": "2026-10-03T00:00:00Z", "since": "2026-10-02T00:00:00Z",
    });
    let row = WorkItem { blocked: Some(wall), ..on_account(session("sess-1", "idle", DEV, "t"), &target.id) };
    let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
    assert!(matches!(switch_session(&row, &target.id, None, &pending, &host.deps), Ok(Switched::Refused(_))));
    let shown = requests.lock().unwrap()[0].clone();
    assert!(shown.contains(r#""blocked":null"#), "lifted while it moves: {shown}");
    let settled = requests.lock().unwrap()[4].clone();
    assert!(
        settled.ends_with(
            r#"{"sessionId":"sess-1","busy":false,"blocked":{"kind":"rate_limit","agent":"claude","window":"weekly","resetsAt":"2026-10-03T00:00:00Z","since":"2026-10-02T00:00:00Z","handled":true}}"#
        ),
        "{settled}"
    );
    // An unwalled row (or a cleared wall) has nothing to put back.
    assert_eq!(row_wall(&session("sess-1", "idle", DEV, "t")), None);
    assert_eq!(row_wall(&WorkItem { blocked: Some(serde_json::Value::Null), ..row.clone() }), None);
    let stampless = WorkItem { blocked: Some(serde_json::json!({"kind": "rate_limit"})), ..row };
    let back = row_wall(&stampless).expect("a wall");
    assert_eq!((back.kind.as_str(), back.resets_at, back.handled), ("rate_limit", None, Some(true)));
}

/// A row whose account moved while no engine ran here wakes ON it; a
/// record that honors the row's account wakes on its recorded login.
#[test]
fn a_wake_honors_a_switch_made_while_no_engine_ran() {
    let mut on_a = record(&temp_dir("pickup-wake-switch").0, "sess-1");
    on_a.set_account(Some("aaaa"));
    on_a.set_honored_row_account(Some("aaaa"));
    assert_eq!(resume_switch(Some("bbbb"), &on_a), Some("bbbb".to_string()));
    assert_eq!(resume_switch(Some("aaaa"), &on_a), None);
    assert_eq!(resume_switch(None, &on_a), None);
    // A start pick moved the run off the row's (walled) login: the row
    // still names the honored one, so the wake keeps the recorded login.
    let mut picked = on_a.clone();
    picked.set_account(Some("cccc"));
    assert_eq!(resume_switch(Some("aaaa"), &picked), None);
    // A record from before the key honors the login it ran on.
    let mut legacy = on_a.clone();
    legacy.extra.remove(crate::run_registry::ROW_ACCOUNT_KEY);
    assert_eq!(legacy.honored_row_account(), "aaaa");
}

#[test]
fn the_briefs_issues_section_names_the_identifiers_in_order() {
    assert_eq!(
        brief_issue_identifiers(
            "## Request\n\nKeep the API stable.\n\n## Issues\n\n- EXP-12 Login fails\n- EXP-13 Cookie\n\n## Parent\n\nx"
        ),
        vec!["EXP-12".to_string(), "EXP-13".to_string()]
    );
    assert_eq!(brief_issue_identifiers("## Issues\n\n- APP-7 First"), vec!["APP-7".to_string()]);
    assert!(brief_issue_identifiers("## Request\n\nFix it.").is_empty());
    // EXP-1341: the titles ride along for the launcher's label.
    assert_eq!(
        brief_issues("## Issues\n\n- APP-7 First one\n- APP-8"),
        vec![("APP-7".to_string(), "First one".to_string()), ("APP-8".to_string(), String::new())]
    );
    assert!(brief_issue_identifiers("## Issues\n\n- not-an-id x").is_empty());
}

// ---- EXP-1334: options change mid-session ----

fn launched_for(row: &WorkItem, mcp: Option<Vec<String>>) -> LiveView {
    LiveView { options: Some(LaunchedOptions::of(row, mcp)), ..LiveView::default() }
}

/// A live row whose options moved past its engine's plans a RECONFIGURE
/// (a Switch with no account): plan mode at once (even mid-turn, no
/// message needed), effort/computer use only with a turn to
/// carry them, the MCP re-check only for an idle row that moved; an
/// engine with unknown options never.
#[test]
fn a_row_whose_options_moved_plans_a_reconfigure() {
    let base = session("s1", "idle", DEV, "t");
    let view = launched_for(&base, Some(Vec::new()));
    let pending = message("m1", "s1", "2026-10-02T00:00:00Z");
    let run = |row: &WorkItem, messages: &[WorkMessage], view: &LiveView| {
        Pass::new(vec![row.clone()], messages.to_vec()).live("s1", view.clone()).run()
    };
    let reconfigure = |row: &WorkItem, messages: &[WorkMessage]| PickupAction::Switch {
        session: row.clone(),
        account: String::new(),
        messages: messages.to_vec(),
    };
    let deliver = PickupAction::Deliver { session_id: "s1".to_string(), messages: vec![pending.clone()] };
    assert_eq!(run(&base, &[pending.clone()], &view), vec![deliver.clone()]);
    assert!(run(&base, &[], &view).is_empty());

    let planned = WorkItem { plan_mode: true, busy: true, ..base.clone() };
    assert_eq!(run(&planned, &[], &view), vec![reconfigure(&planned, &[])]);

    for moved in [
        WorkItem { effort: Some("high".to_string()), ..base.clone() },
        WorkItem { computer_use: true, ..base.clone() },
    ] {
        assert!(run(&moved, &[], &view).is_empty(), "waits for a turn: {moved:?}");
        assert_eq!(run(&moved, &[pending.clone()], &view), vec![reconfigure(&moved, &[pending.clone()])]);
        assert_eq!(run(&moved, &[pending.clone()], &LiveView::default()), vec![deliver.clone()]);
    }
    // A blank effort is the default, like none.
    let blank = WorkItem { effort: Some("  ".to_string()), ..base.clone() };
    assert_eq!(run(&blank, &[pending.clone()], &view), vec![deliver.clone()]);

    // The MCP pick is server-only: a row that moved is re-checked at the
    // next idle turn; never mid-turn, never with an unknown pick.
    let touched = WorkItem { updated_at: Some("2026-10-02T00:00:09Z".to_string()), ..base.clone() };
    assert_eq!(run(&touched, &[pending.clone()], &view), vec![reconfigure(&touched, &[pending.clone()])]);
    assert!(run(&touched, &[], &view).is_empty());
    let busy = WorkItem { busy: true, ..touched.clone() };
    assert_eq!(run(&busy, &[pending.clone()], &view), vec![deliver.clone()]);
    assert_eq!(run(&touched, &[pending.clone()], &launched_for(&base, None)), vec![deliver]);
}

/// Plan mode switches LIVE: no restart, no request, the messages go to
/// the engine as they are, and the row's unmoved account pick is not
/// honored behind a person's back.
#[test]
fn a_plan_mode_change_switches_the_live_engine() {
    let dir = temp_dir("pickup-plan-live");
    let (base, requests) = canned_server_recording(vec![]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let launched = session("sess-1", "idle", DEV, "t");
    host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some("aaaa".to_string()));
    host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&launched, Some(Vec::new()))));
    let row = WorkItem { plan_mode: true, ..on_account(launched.clone(), "bbbb") };
    let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];

    assert_eq!(switch_session(&row, "", None, &pending, &host.deps), Ok(Switched::AlreadyOn));
    assert_eq!(*host.engine.plan_switches.lock().unwrap(), vec![true]);
    assert_eq!(host.engine.delivered_ids(), vec!["m1"]);
    assert_eq!(*host.engine.killed.lock().unwrap(), None);
    assert!(procedures(&requests).is_empty());
    let view = &host.deps.live.live_views()["sess-1"];
    assert_eq!(view.row_account.as_deref(), Some("aaaa"));
    // Honored: the next pass plans nothing more for it.
    assert!(options_delta(&row, view.options.as_ref().unwrap()).plan_mode.is_none());
}

/// Effort / computer use: the idle engine is suspended and
/// the SAME run resumed with the row's new pickers (the plan mode the
/// run is in carried over), the pending message its seed turn. A busy
/// engine is never touched.
#[test]
fn a_launch_option_change_restarts_the_run_between_turns() {
    let dir = temp_dir("pickup-reconfigure");
    let (base, requests) = canned_server_recording(vec![
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let mut low = record(&dir.0, "sess-1");
    low.effort = "low".to_string();
    crate::run_registry::record(&dir.0, low);
    let launched = WorkItem {
        effort: Some("low".to_string()),
        plan_mode: true,
        updated_at: Some("u0".to_string()),
        ..session("sess-1", "idle", DEV, "t")
    };
    let old = Arc::new(FakeEngine::default());
    *old.mode.lock().unwrap() = Some(true);
    host.deps.live.insert_for("sess-1", old.clone(), None, Some(String::new()));
    host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&launched, Some(Vec::new()))));
    let row = WorkItem {
        effort: Some("high".to_string()),
        computer_use: true,
        ..launched.clone()
    };
    let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];

    old.working.store(true, Ordering::SeqCst);
    assert_eq!(switch_session(&row, "", None, &pending, &host.deps), Err(SwitchError::Busy));
    assert_eq!(*old.killed.lock().unwrap(), None, "a turn in flight is never interrupted");
    old.working.store(false, Ordering::SeqCst);

    assert_eq!(switch_session(&row, "", None, &pending, &host.deps), Ok(Switched::Moved));
    assert_eq!(*old.killed.lock().unwrap(), Some("suspended"));
    assert_eq!(
        procedures(&requests),
        vec!["sessions.brief", "mcpServers.resolveForLaunch", "skills.resolveForLaunch", "sessions.report"]
    );
    assert!(old.plan_switches.lock().unwrap().is_empty(), "plan mode never moved");
    let spawned = host.spawned.lock().unwrap().clone();
    assert_eq!(spawned.len(), 1);
    assert_eq!(spawned[0].session_id, "sess-1", "the SAME row");
    assert_eq!(spawned[0].seed_message_id.as_deref(), Some("m1"));
    let options = host.launched.lock().unwrap()[0].clone();
    assert_eq!(options.effort, "high");
    assert!(options.plan_mode);
    assert_eq!(options.computer_use, Some(true));
    let record = crate::run_registry::get(&dir.0, "sess-1").expect("record");
    assert_eq!(record.effort, "high");
    // The new engine honors the row: nothing more to do.
    let honored = host.deps.live.options("sess-1").expect("options");
    assert_eq!(options_delta(&row, &honored), OptionsDelta::default());
}

/// #EXP-2085 regression: a between-turn relaunch (here: a changed
/// effort) stopped the agent and its background shell with it, and said
/// nothing: the agent only noticed on a later turn, the person never.
/// The resumed run now carries the note naming what the restart ended;
/// a relaunch with nothing in the background carries none.
#[test]
fn a_relaunch_tells_the_conversation_which_background_tasks_it_ended() {
    let relaunch = |name: &str, background: &[&str]| {
        let dir = temp_dir(name);
        let (base, _requests) = canned_server_recording(vec![
            (200, BRIEF_OK.to_string()),
            (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
            (200, REPORT_OK.to_string()),
        ]);
        let host = host(&base, &dir.0, |_| {});
        let mut low = record(&dir.0, "sess-1");
        low.effort = "low".to_string();
        crate::run_registry::record(&dir.0, low);
        let launched = WorkItem {
            effort: Some("low".to_string()),
            updated_at: Some("u0".to_string()),
            ..session("sess-1", "idle", DEV, "t")
        };
        let old = Arc::new(FakeEngine::default());
        *old.background.lock().unwrap() = background.iter().map(|task| task.to_string()).collect();
        host.deps.live.insert_for("sess-1", old.clone(), None, Some(String::new()));
        host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&launched, Some(Vec::new()))));
        let row = WorkItem { effort: Some("high".to_string()), ..launched.clone() };
        let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
        assert_eq!(switch_session(&row, "", None, &pending, &host.deps), Ok(Switched::Moved));
        assert_eq!(*old.killed.lock().unwrap(), Some("suspended"));
        let spawned = host.spawned.lock().unwrap().clone();
        assert_eq!(spawned.len(), 1);
        spawned[0].start_note.clone()
    };
    let note = relaunch("pickup-relaunch-note", &["Wait 420 seconds in the background"])
        .expect("the relaunch says what it ended");
    assert_eq!(
        note,
        "Note from Exponential: this device restarted the agent between turns to apply changed settings. \
             The restart ended 1 background task: \u{201c}Wait 420 seconds in the background\u{201d}. \
             Nobody stopped it on purpose: start it again if still needed."
    );
    assert_eq!(relaunch("pickup-relaunch-quiet", &[]), None, "nothing ran in the background");
    let two = relaunch_note(&["bun dev".to_string(), " ".to_string()]).expect("a note");
    assert!(two.contains("ended 2 background tasks: \u{201c}bun dev\u{201d}, an unnamed task. Nobody stopped them"), "{two}");
}

/// A cleared effort restarts on this machine's default, never on the
/// effort the record last ran.
#[test]
fn a_cleared_effort_restarts_on_the_default() {
    let dir = temp_dir("pickup-reconfigure-default");
    let base = canned_server(vec![
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let mut high = record(&dir.0, "sess-1");
    high.effort = "max".to_string();
    crate::run_registry::record(&dir.0, high);
    let launched = WorkItem { effort: Some("max".to_string()), ..session("sess-1", "idle", DEV, "t") };
    host.deps.live.insert_for("sess-1", Arc::new(FakeEngine::default()), None, Some(String::new()));
    host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&launched, Some(Vec::new()))));
    let row = WorkItem { effort: None, ..launched };
    let pending = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
    assert_eq!(switch_session(&row, "", None, &pending, &host.deps), Ok(Switched::Moved));
    assert_eq!(host.launched.lock().unwrap()[0].effort, host.deps.options.effort);
}

/// The MCP pick is re-read between turns once the row moved: the same
/// pick is stamped verified and the message delivered; a moved pick
/// restarts the run (the resume resolves the new pick).
#[test]
fn a_moved_mcp_pick_restarts_the_run_between_turns() {
    let dir = temp_dir("pickup-reconfigure-mcp");
    let picks = |ids: &str| format!(r#"{{"result":{{"data":{{"mcpServerIds":[{ids}]}}}}}}"#);
    let (base, requests) = canned_server_recording(vec![
        (200, picks(r#""srv-a""#)),
        (200, picks(r#""srv-b","srv-a""#)),
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let launched = session("sess-1", "idle", DEV, "t");
    let old = Arc::new(FakeEngine::default());
    host.deps.live.insert_for("sess-1", old.clone(), None, Some(String::new()));
    host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&launched, Some(vec!["srv-a".to_string()]))));

    let touched = WorkItem { updated_at: Some("u1".to_string()), ..launched.clone() };
    let first = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
    assert_eq!(switch_session(&touched, "", None, &first, &host.deps), Ok(Switched::AlreadyOn));
    assert_eq!(old.delivered_ids(), vec!["m1"]);
    let verified = host.deps.live.options("sess-1").expect("options");
    assert_eq!(verified.mcp_checked_at.as_deref(), Some("u1"));
    assert!(!options_delta(&touched, &verified).mcp_due);

    let moved = WorkItem { updated_at: Some("u2".to_string()), ..launched };
    let second = vec![message("m2", "sess-1", "2026-10-02T00:00:02Z")];
    assert_eq!(switch_session(&moved, "", None, &second, &host.deps), Ok(Switched::Moved));
    assert_eq!(*old.killed.lock().unwrap(), Some("suspended"));
    assert_eq!(
        procedures(&requests),
        vec![
            "sessions.mcpPicks",
            "sessions.mcpPicks",
            "sessions.brief",
            "mcpServers.resolveForLaunch", "skills.resolveForLaunch",
            "sessions.report",
        ]
    );
    assert_eq!(host.spawned.lock().unwrap()[0].seed_message_id.as_deref(), Some("m2"));
}

/// #EXP-1658: the skill pick rides the same between-turn check: an
/// unmoved pick is stamped verified and the message delivered; a moved
/// one restarts the run (the resume re-resolves and rewrites the skills).
#[test]
fn a_moved_skill_pick_restarts_the_run_between_turns() {
    let dir = temp_dir("pickup-skill-pick");
    let picks = |ids: &str| format!(r#"{{"result":{{"data":{{"skillIds":[{ids}]}}}}}}"#);
    let (base, requests) = canned_server_recording(vec![
        (200, picks(r#""k-a""#)),
        (200, picks(r#""k-b","k-a""#)),
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let launched = session("sess-1", "idle", DEV, "t");
    let old = Arc::new(FakeEngine::default());
    host.deps.live.insert_for("sess-1", old.clone(), None, Some(String::new()));
    // No team MCP baseline: only the skill pick is compared.
    host.deps.live.set_options(
        "sess-1",
        Some(LaunchedOptions::of(&launched, None).with_skills(Some(vec!["k-a".to_string()]))),
    );

    let touched = WorkItem { updated_at: Some("u1".to_string()), ..launched.clone() };
    let first = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
    assert_eq!(switch_session(&touched, "", None, &first, &host.deps), Ok(Switched::AlreadyOn));
    assert_eq!(old.delivered_ids(), vec!["m1"]);
    let verified = host.deps.live.options("sess-1").expect("options");
    assert_eq!(verified.mcp_checked_at.as_deref(), Some("u1"));
    assert!(!options_delta(&touched, &verified).mcp_due);

    let moved = WorkItem { updated_at: Some("u2".to_string()), ..launched };
    let second = vec![message("m2", "sess-1", "2026-10-02T00:00:02Z")];
    assert_eq!(switch_session(&moved, "", None, &second, &host.deps), Ok(Switched::Moved));
    assert_eq!(*old.killed.lock().unwrap(), Some("suspended"));
    assert_eq!(
        procedures(&requests),
        vec![
            "sessions.skillPicks",
            "sessions.skillPicks",
            "sessions.brief",
            "mcpServers.resolveForLaunch",
            "skills.resolveForLaunch",
            "sessions.report",
        ]
    );
}

/// EXP-1280: plan mode is Exponential's flag, so the engine's own mode
/// never moves the row: a run reading Build under a planning row plans
/// nothing and reports nothing (only a person's pick switches it).
#[test]
fn the_engines_plan_mode_never_writes_the_row() {
    let dir = temp_dir("pickup-agent-plan");
    let (base, requests) = canned_server_recording(vec![(200, REPORT_OK.to_string())]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let planning = WorkItem {
        plan_mode: true,
        updated_at: Some("u1".to_string()),
        ..session("sess-1", "idle", DEV, "t")
    };
    host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some(String::new()));
    host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&planning, Some(Vec::new()))));
    let pass = |row: &WorkItem| {
        host.deps.live.settle_options(std::slice::from_ref(row));
        plan(PickupInput {
            device_id: DEV,
            sessions: std::slice::from_ref(row),
            messages: &[],
            live: &host.deps.live.live_views(),
            in_flight: &HashSet::new(),
            revive_held: &HashSet::new(),
            wall_due: &HashSet::new(),
            moves: &[],
            member_inputs: &MemberInputs::default(),
            sessions_complete: true,
        })
    };
    *host.engine.mode.lock().unwrap() = Some(false);
    assert!(pass(&planning).is_empty());
    assert!(procedures(&requests).is_empty(), "no sessions.report");
    // A person's pick still switches it.
    let off = WorkItem { plan_mode: false, updated_at: Some("u2".to_string()), ..planning };
    assert!(matches!(pass(&off).as_slice(), [PickupAction::Switch { account, .. }] if account.is_empty()));
    assert_eq!(switch_session(&off, "", None, &[], &host.deps), Ok(Switched::AlreadyOn));
    assert_eq!(*host.engine.plan_switches.lock().unwrap(), vec![false]);
    assert!(procedures(&requests).is_empty());
}

/// EXP-1280: a card the session posted through a tool, answered.
fn tool_card(id: &str, session_id: &str, card: serde_json::Value) -> WorkMessage {
    WorkMessage {
        author_kind: Some("agent".to_string()),
        author_session_id: Some(session_id.to_string()),
        body: Some(String::new()),
        card: Some(card),
        answered_at: Some("2026-10-02T00:00:05Z".to_string()),
        ..message(id, session_id, "2026-10-02T00:00:00Z")
    }
}

fn approved_plan() -> serde_json::Value {
    serde_json::json!({"kind": "plan", "pages": [{"text": "1. One"}], "decision": "approved", "fresh": false})
}

/// EXP-1280: an answered tool-posted card of a live session is the
/// agent's next turn ([`PickupAction::DeliverAnswer`], the fixture's
/// answer text); an engine card (`questionId`), an unanswered, consumed,
/// handed or open one, and another session's card are not.
#[test]
fn an_answered_tool_card_is_delivered_as_the_next_turn() {
    // #EXP-2324: an answer's pictures and files end its text (the
    // engine localizes them like a message's), the fresh one's too.
    let shot = serde_json::json!([{"id": "11111111-2222-3333-4444-555555555555", "name": "a.png", "image": true}]);
    let fresh = serde_json::json!({"kind": "plan", "pages": [{"text": "1. One"}], "decision": "approved", "fresh": true, "answerAttachments": shot});
    let rejected = serde_json::json!({"kind": "plan", "pages": [{"text": "1."}], "decision": "rejected", "feedback": "Smaller."});
    let question = serde_json::json!({"kind": "question", "question": "Which?", "options": ["a"], "answers": ["a"]});
    let mut engine_card = tool_card("e1", "l1", question.clone());
    engine_card.card.as_mut().unwrap()["questionId"] = serde_json::json!("q-9");
    let mut unanswered = tool_card("u1", "l1", question.clone());
    unanswered.answered_at = None;
    // Another session's card is ITS input (a child asking), never a
    // tool card of this one.
    let mut foreign = tool_card("x1", "l1", question.clone());
    foreign.author_session_id = Some("other".to_string());
    assert!(!is_answered_tool_card(&foreign) && is_pending_input(&foreign));
    let messages = vec![
        tool_card("p1", "l1", approved_plan()),
        tool_card("p2", "l2", fresh),
        tool_card("p3", "l3", rejected),
        tool_card("q1", "l4", question),
        engine_card,
        unanswered,
        consumed(tool_card("c1", "l1", approved_plan())),
        tool_card("h1", "l1", approved_plan()),
    ];
    let sessions: Vec<WorkItem> =
        ["l1", "l2", "l3", "l4"].iter().map(|id| session(id, "idle", DEV, "t")).collect();
    let actions = Pass::new(sessions, messages)
        .live("l1", handed(&["h1"]))
        .live("l2", LiveView::default())
        .live("l3", LiveView::default())
        .live("l4", LiveView::default())
        .run();
    let delivered: Vec<(String, String, bool, bool)> = actions
        .iter()
        .filter_map(|action| match action {
            PickupAction::DeliverAnswer { message_id, text, approved, fresh, .. } => {
                Some((message_id.clone(), text.clone(), *approved, *fresh))
            }
            _ => None,
        })
        .collect();
    assert_eq!(actions.len(), delivered.len(), "{actions:?}");
    assert_eq!(
        delivered,
        vec![
            ("p1".to_string(), "Plan approved. Go ahead.".to_string(), true, false),
            (
                "p2".to_string(),
                "Plan approved. Implement the following plan:\n\n1. One\n\n![image](/api/attachments/11111111-2222-3333-4444-555555555555)".to_string(),
                true,
                true
            ),
            ("p3".to_string(), "Plan not approved. Keep planning.\n\nFeedback: Smaller.".to_string(), false, false),
            ("q1".to_string(), "Answer to \"Which?\": a".to_string(), false, false),
        ]
    );
}

/// EXP-1280: the server flips `plan_mode` off on approval; when that row
/// lands in the same pass as the approved card, the flip is the
/// approval (delivered silently), never a person's switch. Executing it
/// honors `plan_mode = false`, marks the card handed (delivered once)
/// and hands the engine the answer.
#[test]
fn an_approval_leaves_plan_mode_silently() {
    let dir = temp_dir("pickup-approval");
    let (base, _requests) = canned_server_recording(vec![]);
    let host = host(&base, &dir.0, |_| {});
    let planning = WorkItem { plan_mode: true, ..session("sess-1", "idle", DEV, "t") };
    host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some(String::new()));
    host.deps.live.set_options("sess-1", Some(LaunchedOptions::of(&planning, Some(Vec::new()))));
    let flipped = WorkItem { plan_mode: false, ..planning.clone() };
    let card = tool_card("p1", "sess-1", approved_plan());
    let pass = |row: &WorkItem, messages: &[WorkMessage]| {
        plan(PickupInput {
            device_id: DEV,
            sessions: std::slice::from_ref(row),
            messages,
            live: &host.deps.live.live_views(),
            in_flight: &HashSet::new(),
            revive_held: &HashSet::new(),
            wall_due: &HashSet::new(),
            moves: &[],
            member_inputs: &MemberInputs::default(),
            sessions_complete: true,
        })
    };
    let actions = pass(&flipped, std::slice::from_ref(&card));
    assert!(matches!(actions.as_slice(), [PickupAction::DeliverAnswer { approved: true, .. }]), "{actions:?}");
    execute(&actions[0], &host.deps).unwrap();
    assert_eq!(
        *host.engine.answered.lock().unwrap(),
        vec![("p1".to_string(), "Plan approved. Go ahead.".to_string(), true, false)]
    );
    assert!(host.engine.plan_switches.lock().unwrap().is_empty(), "no person's switch, no steered line");
    assert!(!host.deps.live.options("sess-1").unwrap().plan_mode);
    // Delivered once; the flipped row is no switch either.
    assert!(pass(&flipped, std::slice::from_ref(&card)).is_empty());
    // The card landed BEFORE the session row: the stale planning row is
    // no person's switch back until a row echoes the flip.
    let stale = pass(&planning, std::slice::from_ref(&card));
    assert!(stale.is_empty(), "stale until echoed: {stale:?}");
    host.deps.live.settle_options(std::slice::from_ref(&flipped));
    assert!(host.deps.live.options("sess-1").unwrap().plan_approved.is_none());
    let picked = WorkItem { plan_mode: true, ..flipped };
    assert!(matches!(
        pass(&picked, std::slice::from_ref(&card)).as_slice(),
        [PickupAction::Switch { account, .. }] if account.is_empty()
    ));
}

/// EXP-1280: the session row and the card reach the device through
/// separate shapes. A row already flipped `plan_mode=false` while the
/// session's own plan card is still unanswered (or answered and not
/// handed yet) is the server's approval on its way, never a person's
/// switch: no Switch (no "Plan mode is off: go ahead." turn of its own),
/// and the answered card arriving next is delivered as the approval. A
/// question card, a consumed card or an engine's card holds nothing; an
/// ON-flip is a person's even with a plan card open.
#[test]
fn a_plan_mode_off_flip_waits_for_the_plan_card_it_belongs_to() {
    let planning = WorkItem { plan_mode: true, ..session("sess-1", "idle", DEV, "t") };
    let flipped = WorkItem { plan_mode: false, ..planning.clone() };
    let view = LiveView { options: Some(LaunchedOptions::of(&planning, Some(Vec::new()))), ..LiveView::default() };
    let mut open = tool_card("p1", "sess-1", serde_json::json!({"kind": "plan", "pages": [{"text": "1. One"}]}));
    open.answered_at = None;
    // The flipped row lands first: held, nothing steered.
    let first = Pass::new(vec![flipped.clone()], vec![open.clone()]).live("sess-1", view.clone()).run();
    assert!(first.is_empty(), "held for the card: {first:?}");
    // The card lands answered: the approval, delivered silently.
    let next =
        Pass::new(vec![flipped.clone()], vec![tool_card("p1", "sess-1", approved_plan())]).live("sess-1", view.clone()).run();
    assert!(matches!(next.as_slice(), [PickupAction::DeliverAnswer { approved: true, .. }]), "{next:?}");
    // A rejection not handed yet holds it too: the row is no person's
    // word until the card is consumed.
    let rejected = tool_card(
        "p1",
        "sess-1",
        serde_json::json!({"kind": "plan", "pages": [{"text": "1."}], "decision": "rejected", "feedback": "Smaller."}),
    );
    let held = Pass::new(vec![flipped.clone()], vec![rejected]).live("sess-1", view.clone()).run();
    assert!(matches!(held.as_slice(), [PickupAction::DeliverAnswer { approved: false, .. }]), "{held:?}");
    // No open plan card of its own: a person's switch, as before.
    let mut question =
        tool_card("q1", "sess-1", serde_json::json!({"kind": "question", "question": "Which?", "options": ["a"]}));
    question.answered_at = None;
    let mut engines = open.clone();
    engines.id = "e1".to_string();
    engines.card.as_mut().unwrap()["questionId"] = serde_json::json!("q-9");
    let switched =
        Pass::new(vec![flipped.clone()], vec![question, consumed(open.clone()), engines]).live("sess-1", view.clone()).run();
    assert!(matches!(switched.as_slice(), [PickupAction::Switch { account, .. }] if account.is_empty()), "{switched:?}");
    // An ON-flip goes through with the card open.
    let mut off = view.clone();
    off.options.as_mut().unwrap().plan_mode = false;
    let on = Pass::new(vec![planning.clone()], vec![open]).live("sess-1", off).run();
    assert!(matches!(on.as_slice(), [PickupAction::Switch { account, .. }] if account.is_empty()), "{on:?}");
}

/// EXP-1280: an answered tool card whose session has no engine here (the
/// host restarted while the card waited) wakes it: a Resume seeded with
/// the answer text.
#[test]
fn an_answered_tool_card_resumes_a_session_without_an_engine() {
    let actions = Pass::new(
        vec![session("s1", "idle", DEV, "t")],
        vec![tool_card("p1", "s1", approved_plan())],
    )
    .run();
    match actions.as_slice() {
        [PickupAction::Resume { session, messages }] => {
            assert_eq!(session.id, "s1");
            assert_eq!(messages.len(), 1);
            assert_eq!(messages[0].id, "p1");
            assert_eq!(messages[0].body.as_deref(), Some("Plan approved. Go ahead."));
        }
        other => panic!("{other:?}"),
    }
}

/// #EXP-1561: a DISMISSED tool card reaches the agent as its dismissed
/// line (plan-card.json `answerText.dismissedPlan` / `dismissedQuestion`):
/// never an approval, never fresh.
#[test]
fn a_dismissed_tool_card_is_delivered_as_its_dismissed_line() {
    let plan = serde_json::json!({"kind": "plan", "pages": [{"text": "1. One"}], "decision": "dismissed", "fresh": false, "dismissed": true});
    let question = serde_json::json!({"kind": "question", "question": "Which?", "options": ["A"], "dismissed": true});
    assert!(is_answered_tool_card(&tool_card("p1", "l1", plan.clone())));
    assert!(!card_approved(&plan) && !card_fresh(&plan));
    let actions = Pass::new(
        vec![session("l1", "idle", DEV, "t")],
        vec![tool_card("p1", "l1", plan), tool_card("q1", "l1", question)],
    )
    .live("l1", LiveView::default())
    .run();
    let delivered: Vec<(&str, &str, bool, bool)> = actions
        .iter()
        .filter_map(|action| match action {
            PickupAction::DeliverAnswer { message_id, text, approved, fresh, .. } => {
                Some((message_id.as_str(), text.as_str(), *approved, *fresh))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        delivered,
        vec![
            ("p1", "Plan dismissed: it no longer needs a decision. Don't wait for it; carry on.", false, false),
            ("q1", "Dismissed: \"Which?\" no longer needs an answer. Don't wait for it; carry on.", false, false),
        ],
        "{actions:?}"
    );
    let input = runner_core::work::AnswerInput { message_id: "q1".into(), dismissed: Some(true), ..Default::default() };
    assert_eq!(sealed_answer(&input), Ok(None), "a dismiss re-seals nothing");
}

fn superseded_plan() -> serde_json::Value {
    serde_json::json!({"kind": "plan", "pages": [{"text": "1. Old"}], "decision": "superseded"})
}

/// FEED-140: a plan card the server resolved `superseded` (the agent
/// posted a newer plan) is never the agent's next turn — not on a live
/// engine, not as a wake — and holds no plan open; the newer approved
/// card beside it still delivers.
#[test]
fn a_superseded_plan_card_is_never_delivered() {
    let superseded = tool_card("p-old", "l1", superseded_plan());
    assert!(!is_answered_tool_card(&superseded));
    assert!(!is_open_own_plan_card(&superseded));
    assert!(!card_approved(&superseded_plan()) && !card_fresh(&superseded_plan()));

    let live = Pass::new(
        vec![session("l1", "idle", DEV, "t")],
        vec![superseded.clone(), tool_card("p-new", "l1", approved_plan())],
    )
    .live("l1", LiveView::default())
    .run();
    let delivered: Vec<&str> = live
        .iter()
        .filter_map(|action| match action {
            PickupAction::DeliverAnswer { message_id, .. } => Some(message_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(delivered, vec!["p-new"], "{live:?}");

    let alone = Pass::new(vec![session("l1", "idle", DEV, "t")], vec![superseded.clone()])
        .live("l1", LiveView::default())
        .run();
    assert!(alone.is_empty(), "{alone:?}");

    // No engine here: a superseded card wakes nothing.
    let asleep = Pass::new(vec![session("s1", "idle", DEV, "t")], vec![tool_card("p-old", "s1", superseded_plan())]).run();
    assert!(!asleep.iter().any(|action| matches!(action, PickupAction::Resume { .. })), "{asleep:?}");
}

/// FEED-140: an engine-posted plan card (`questionId`, an open ask)
/// resolved `superseded` is no answer to that ask.
#[test]
fn a_superseded_open_card_answers_no_ask() {
    let mut row = tool_card("c1", "s1", superseded_plan());
    row.card.as_mut().unwrap()["questionId"] = serde_json::json!("q-1");
    let view = LiveView {
        open_cards: HashMap::from([("c1".to_string(), "q-1".to_string())]),
        ..LiveView::default()
    };
    let actions = Pass::new(vec![session("s1", "running", DEV, "t")], vec![row]).live("s1", view).run();
    assert!(actions.is_empty(), "{actions:?}");
}

/// FEED-129: a Resume carries EVERY pending message (inputs oldest
/// first, then answered cards), so a wake the host refused for an older
/// set (`refused_before` memo) is tried again on the next message — the
/// oldest alone matched the memo forever, and the session never resumed.
#[test]
fn a_resume_carries_every_pending_message_so_a_new_one_retries_a_refused_wake() {
    let rows = vec![
        message("m2", "s1", "2026-10-02T00:00:02Z"),
        tool_card("p1", "s1", approved_plan()),
        message("m1", "s1", "2026-10-02T00:00:01Z"),
    ];
    let actions = Pass::new(vec![session("s1", "idle", DEV, "t")], rows.clone()).run();
    let ids: Vec<&str> = match actions.as_slice() {
        [PickupAction::Resume { session, messages }] if session.id == "s1" => {
            messages.iter().map(|m| m.id.as_str()).collect()
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(ids, vec!["m1", "m2", "p1"]);

    // The memo the host keeps: refused for {m1}, a wake for {m1, m2} is
    // not "refused before" — the new message gets its attempt.
    let live = LiveRegistry::default();
    live.note_refused("s1", &[&rows[2]], "why");
    assert!(live.refused_before("s1", &[&rows[2]]));
    assert!(!live.refused_before("s1", &[&rows[2], &rows[0]]));
}

/// #EXP-2081: the backoff of a refused wake has run out.
fn expire_refusal_backoff(live: &LiveRegistry, session_id: &str) {
    locked(&live.refused).get_mut(session_id).unwrap().retry_at = std::time::Instant::now();
}

/// #EXP-2081: a refusal the person has to act on (here: an agent's tree
/// with no team to scope its key to) ANSWERS the pending messages: they
/// are consumed after the refusal reply, like a failed start's, so no
/// client reads them "Sending" for ever. The next message tries again
/// and is answered (and consumed) in turn.
#[test]
fn a_wake_refused_for_good_consumes_the_messages_it_answered() {
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-refused-for-good");
    let (base, requests) = canned_server_recording(vec![
        (200, BRIEF_OK.to_string()),
        (200, REPLY_OK.to_string()),
        (200, REPORT_OK.to_string()),
        (200, CONSUME_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, REPLY_OK.to_string()),
        (200, REPORT_OK.to_string()),
        (200, CONSUME_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let row = WorkItem { team_id: None, ..agent("agent-1", "idle") };
    let rows = vec![message("m1", "agent-1", "2026-10-02T00:00:01Z")];
    assert_eq!(resume_session(&row, &rows, &host.deps), Ok(Vec::new()));
    assert_eq!(
        procedures(&requests),
        vec!["sessions.brief", "sessions.reply", "sessions.report", "sessions.consume"]
    );
    {
        let requests = requests.lock().unwrap();
        assert!(requests[1].contains("its team is unknown"), "{}", requests[1]);
        assert!(requests[2].ends_with(r#"{"sessionId":"agent-1","status":"idle","busy":false,"deviceId":"dev-1"}"#), "{}", requests[2]);
        assert!(requests[3].contains(r#""messageIds":["m1"]"#), "{}", requests[3]);
    }
    // A pass before the consume synced: nothing is tried or said again.
    assert_eq!(resume_session(&row, &rows, &host.deps), Ok(Vec::new()));
    assert_eq!(requests.lock().unwrap().len(), 4);
    // The next message gets its own attempt, answer and consume.
    let rows = vec![rows[0].clone(), message("m2", "agent-1", "2026-10-02T00:00:02Z")];
    assert_eq!(resume_session(&row, &rows, &host.deps), Ok(Vec::new()));
    assert_eq!(procedures(&requests)[4..], ["sessions.brief", "sessions.reply", "sessions.report", "sessions.consume"]);
    let consumed = requests.lock().unwrap()[7].clone();
    assert!(consumed.contains(r#""messageIds":["m2"]"#), "{consumed}");
    assert!(host.spawned.lock().unwrap().is_empty());
}

/// #EXP-2081: a refusal whose cause can pass by itself (here: the
/// device cannot run the engine yet) keeps the messages pending, is
/// said ONCE, and is tried again on a backoff with NO new message: a
/// retry refused the same way stays quiet, and once the cause is gone
/// the same messages wake the session.
#[test]
fn a_wake_refused_for_a_passing_cause_is_retried_on_a_backoff_without_a_new_message() {
    let _serial = crate::sealing::test_support::serial();
    let _plain = crate::sealing::test_support::allow_plain();
    let dir = temp_dir("pickup-refused-retry");
    let (base, requests) = canned_server_recording(vec![
        (200, BRIEF_OK.to_string()),
        (200, REPLY_OK.to_string()),
        (200, REPORT_OK.to_string()),
        (200, BRIEF_OK.to_string()),
    ]);
    let not_ready = host(&base, &dir.0, |coding| coding.acp_available = false);
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let row = session("sess-1", "idle", DEV, "t");
    let rows = vec![message("m1", "sess-1", "2026-10-02T00:00:01Z")];
    let refused = resume_session(&row, &rows, &not_ready.deps);
    assert!(matches!(&refused, Err(WakeError::Other(reason)) if reason.contains("cannot run a session")), "{refused:?}");
    // Said and idled; the messages stay pending (no consume).
    assert_eq!(procedures(&requests), vec!["sessions.brief", "sessions.reply", "sessions.report"]);
    // Inside the backoff nothing is tried.
    let held = resume_session(&row, &rows, &not_ready.deps);
    assert_eq!(held, Err(WakeError::Backoff));
    assert_eq!(requests.lock().unwrap().len(), 3);
    // The backoff ran out, the cause is still there: tried, not said again.
    expire_refusal_backoff(&not_ready.deps.live, "sess-1");
    assert!(resume_session(&row, &rows, &not_ready.deps).is_err());
    assert_eq!(procedures(&requests), vec!["sessions.brief", "sessions.reply", "sessions.report", "sessions.brief"]);
    assert!(resume_session(&row, &rows, &not_ready.deps).is_err(), "the second refusal backs off again, for longer");
    assert_eq!(requests.lock().unwrap().len(), 4);
    // The cause is gone (the same registry, a device that can run it).
    let base = canned_server(vec![(200, BRIEF_OK.to_string()), (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string())]);
    let mut ready = host(&base, &dir.0, |_| {});
    ready.deps.live = Arc::clone(&not_ready.deps.live);
    expire_refusal_backoff(&ready.deps.live, "sess-1");
    assert_eq!(resume_session(&row, &rows, &ready.deps).unwrap(), vec!["m1"]);
    assert_eq!(ready.spawned.lock().unwrap().len(), 1);
    assert!(locked(&ready.deps.live.refused).is_empty(), "an engine came up: nothing is remembered");
}

/// #EXP-2081: the memo's schedule: 30 s, doubling, at most 10 min; the
/// same reason counts as said only while its memo stands.
#[test]
fn a_refused_set_backs_off_longer_each_time() {
    let secs = |attempts| refusal_backoff(attempts).as_secs();
    assert_eq!([secs(1), secs(2), secs(3), secs(5), secs(6), secs(40)], [30, 60, 120, 480, 600, 600]);
    let live = LiveRegistry::default();
    let m1 = message("m1", "s1", "t");
    assert!(!live.refusal_said("s1", "why"));
    live.note_refused("s1", &[&m1], "why");
    live.note_refused("s1", &[&m1], "why");
    assert_eq!(locked(&live.refused)["s1"].attempts, 2);
    assert!(live.refusal_said("s1", "why") && !live.refusal_said("s1", "another reason"));
    // A new message drops the memo: tried and explained afresh.
    let m2 = message("m2", "s1", "t");
    assert!(!live.refused_before("s1", &[&m1, &m2]));
    assert!(!live.refusal_said("s1", "why"));
}

/// A reported value keeps the OLD value stale only until it is echoed
/// or [`REPORT_ECHO_WAIT`] passed; the reported value itself and an
/// absent report are never stale.
#[test]
fn a_report_keeps_the_old_value_stale_until_echoed_or_timed_out() {
    let now = std::time::Instant::now();
    assert!(report_unechoed(Some(&(false, now)), &true));
    assert!(!report_unechoed(Some(&(false, now)), &false));
    assert!(!report_unechoed::<bool>(None, &true));
    assert!(report_unechoed(Some(&("haiku".to_string(), now)), &"opus".to_string()));
    if let Some(long_ago) = now.checked_sub(REPORT_ECHO_WAIT + std::time::Duration::from_secs(1)) {
        assert!(!report_unechoed(Some(&(false, long_ago)), &true), "past the wait the row speaks");
    }
    let mut options = LaunchedOptions::of(&session("s1", "idle", DEV, "t"), None);
    options.model_reported = Some(("haiku".to_string(), now));
    let stale = WorkItem { model: Some("opus".to_string()), ..session("s1", "idle", DEV, "t") };
    assert_eq!(options_delta(&stale, &options), OptionsDelta::default());
    options.settle_reports(&stale);
    assert!(options.model_reported.is_some(), "no echo yet");
    let echo = WorkItem { model: Some("haiku".to_string()), ..session("s1", "idle", DEV, "t") };
    options.settle_reports(&echo);
    assert!(options.model_reported.is_none());
}

/// The model follows either path: a person's `sessions.configure
/// {model}` switches the live run at once (no restart), and the agent's
/// own `/model` is written back onto the row (so a resume launches on
/// it) — the stale pre-report row moving nothing, a model outside the
/// agent's vocabulary never written.
#[test]
fn the_model_follows_the_row_and_the_agent() {
    let dir = temp_dir("pickup-model");
    let (base, requests) = canned_server_recording(vec![(200, REPORT_OK.to_string())]);
    let host = host(&base, &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    let launched = WorkItem {
        model: Some("opus".to_string()),
        updated_at: Some("u1".to_string()),
        ..session("sess-1", "idle", DEV, "t")
    };
    host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some(String::new()));
    host.deps.live.set_options(
        "sess-1",
        Some(LaunchedOptions::of(&launched, Some(Vec::new())).for_agent(CodingAgent::Claude)),
    );
    *host.engine.model.lock().unwrap() = Some("opus".to_string());
    let pass = |row: &WorkItem| {
        host.deps.live.settle_options(std::slice::from_ref(row));
        plan(PickupInput {
            device_id: DEV,
            sessions: std::slice::from_ref(row),
            messages: &[],
            live: &host.deps.live.live_views(),
            in_flight: &HashSet::new(),
            revive_held: &HashSet::new(),
            wall_due: &HashSet::new(),
            moves: &[],
            member_inputs: &MemberInputs::default(),
            sessions_complete: true,
        })
    };
    assert!(pass(&launched).is_empty());

    // A person picks fable: switched live, no restart, no request.
    let picked = WorkItem { model: Some("fable".to_string()), updated_at: Some("u2".to_string()), ..launched.clone() };
    assert!(matches!(pass(&picked).as_slice(), [PickupAction::Switch { account, .. }] if account.is_empty()));
    assert_eq!(switch_session(&picked, "", None, &[], &host.deps), Ok(Switched::AlreadyOn));
    assert_eq!(*host.engine.model_switches.lock().unwrap(), vec!["fable".to_string()]);
    assert!(host.spawned.lock().unwrap().is_empty());
    assert!(procedures(&requests).is_empty());
    assert!(pass(&picked).is_empty());

    // The agent's own `/model haiku`: written back, honored.
    *host.engine.model.lock().unwrap() = Some("haiku".to_string());
    assert!(matches!(pass(&picked).as_slice(), [PickupAction::Switch { .. }]));
    assert_eq!(switch_session(&picked, "", None, &[], &host.deps), Ok(Switched::AlreadyOn));
    assert_eq!(procedures(&requests), vec!["sessions.report"]);
    let report = requests.lock().unwrap()[0].clone();
    assert!(report.ends_with(r#"{"sessionId":"sess-1","model":"haiku"}"#), "{report}");
    assert_eq!(host.engine.model_switches.lock().unwrap().len(), 1, "never switched back");
    assert!(pass(&picked).is_empty(), "the stale row moves nothing");
    let echoed = WorkItem { model: Some("haiku".to_string()), updated_at: Some("u3".to_string()), ..picked };
    assert!(pass(&echoed).is_empty());

    // A model id outside the vocabulary is never written back.
    *host.engine.model.lock().unwrap() = Some("claude-opus-4-1-20250805".to_string());
    assert!(pass(&echoed).is_empty());
}

/// EXP-1281: a person's `/model` typed into a walled run, then an account
/// switch before the row echoes it — the resumed run keeps the person's
/// model (never the stale row's, never the launch's), and so does the
/// run record a later wake falls back to.
#[test]
fn an_account_switch_keeps_the_model_the_run_is_on() {
    let dir = temp_dir("pickup-switch-model");
    let (base, requests) = canned_server_recording(vec![
        (200, REPORT_OK.to_string()),
        (200, REPORT_OK.to_string()),
        (200, BRIEF_OK.to_string()),
        (200, RESOLVE_NONE.to_string()), (200, SKILLS_NONE.to_string()),
        (200, REPORT_OK.to_string()),
    ]);
    let host = host(&base, &dir.0, |_| {});
    let target = crate::agent_profiles::create(&dir.0, CodingAgent::Claude).unwrap();
    let mut on_a = record(&dir.0, "sess-1");
    on_a.set_account(Some(crate::test_support::TEST_PROFILE));
    on_a.model = "fable".to_string();
    crate::run_registry::record(&dir.0, on_a);
    let launched = WorkItem {
        model: Some("fable".to_string()),
        updated_at: Some("u1".to_string()),
        ..on_account(session("sess-1", "idle", DEV, "t"), crate::test_support::TEST_PROFILE)
    };
    let old = Arc::new(FakeEngine::default());
    host.deps.live.insert_for(
        "sess-1",
        old.clone(),
        None,
        Some(crate::test_support::TEST_PROFILE.to_string()),
    );
    host.deps.live.set_options(
        "sess-1",
        Some(LaunchedOptions::of(&launched, Some(Vec::new())).for_agent(CodingAgent::Claude)),
    );
    // The person's `/model opus`, not on the row yet.
    *old.model.lock().unwrap() = Some("opus".to_string());
    let switched = WorkItem { updated_at: Some("u2".to_string()), ..on_account(launched, &target.id) };

    assert_eq!(switch_session(&switched, &target.id, Some("moved"), &[], &host.deps), Ok(Switched::Moved));
    let launched = host.launched.lock().unwrap().clone();
    assert_eq!(launched.last().map(|options| options.model.as_str()), Some("opus"));
    assert_eq!(crate::run_registry::get(&dir.0, "sess-1").expect("record").model, "opus");
    let first = requests.lock().unwrap()[0].clone();
    assert!(first.ends_with(r#"{"sessionId":"sess-1","model":"opus"}"#), "{first}");
    // The stale row (still fable) never switches the new run back.
    let options = host.deps.live.options("sess-1").expect("options");
    assert_eq!(options.model.as_deref(), Some("opus"));
    assert_eq!(options_delta(&switched, &options).model, None);
}

/// EXP-1401: a rate-limit model wall the server clears by moving the
/// row's model (`blocked` → null, `model` → the new pick) carries the
/// messages queued behind it: a live engine gets a reconfigure Switch
/// with every pending message (the switch moves the model live and
/// hands them, oldest first); a row with no engine here gets a Resume
/// with all of them.
#[test]
fn a_cleared_model_wall_hands_the_queued_messages() {
    let walled = WorkItem {
        model: Some("opus".to_string()),
        updated_at: Some("u1".to_string()),
        blocked: Some(serde_json::json!({"kind": "rate_limit", "model": "opus"})),
        ..session("sess-1", SESSION_STATUS_IDLE, DEV, "2026-10-01T00:00:00Z")
    };
    let cleared = WorkItem {
        model: Some("fable".to_string()),
        updated_at: Some("u2".to_string()),
        blocked: Some(serde_json::Value::Null),
        ..walled.clone()
    };
    let queued = vec![
        message("m2", "sess-1", "2026-10-02T00:00:02Z"),
        message("m1", "sess-1", "2026-10-02T00:00:01Z"),
    ];
    let ids = |messages: &[WorkMessage]| messages.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
    let view = LiveView {
        row_account: Some(String::new()),
        options: Some(LaunchedOptions::of(&walled, Some(Vec::new())).for_agent(CodingAgent::Claude)),
        agent_model: Some("opus".to_string()),
        ..LiveView::default()
    };

    // Live engine: one reconfigure carrying both messages, no delivery
    // racing it.
    let actions = Pass::new(vec![cleared.clone()], queued.clone()).live("sess-1", view.clone()).run();
    match actions.as_slice() {
        [PickupAction::Switch { session, account, messages }] => {
            assert_eq!(session.id, "sess-1");
            assert!(account.is_empty(), "a reconfigure, not an account move");
            assert_eq!(ids(messages), vec!["m1", "m2"]);
        }
        other => panic!("expected one Switch, got {other:?}"),
    }

    // No engine here (the walled run exited): a Resume with both.
    let actions = Pass::new(vec![cleared.clone()], queued.clone()).run();
    match actions.as_slice() {
        [PickupAction::Resume { session, messages }] => {
            assert_eq!(session.id, "sess-1");
            assert_eq!(ids(messages), vec!["m1", "m2"]);
        }
        other => panic!("expected one Resume, got {other:?}"),
    }

    // The switch itself: the model moves live, both messages are handed
    // in order, nothing relaunches.
    let dir = temp_dir("pickup-model-wall");
    let host = host("http://127.0.0.1:9", &dir.0, |_| {});
    crate::run_registry::record(&dir.0, record(&dir.0, "sess-1"));
    host.deps.live.insert_for("sess-1", host.engine.clone(), None, Some(String::new()));
    host.deps.live.set_options("sess-1", view.options.clone());
    *host.engine.model.lock().unwrap() = Some("opus".to_string());
    let Some(PickupAction::Switch { messages, .. }) = Pass::new(vec![cleared.clone()], queued.clone())
        .live("sess-1", host.deps.live.live_views().remove("sess-1").unwrap())
        .run()
        .into_iter()
        .next()
    else {
        panic!("expected a Switch");
    };
    assert_eq!(switch_session(&cleared, "", None, &messages, &host.deps), Ok(Switched::AlreadyOn));
    assert_eq!(*host.engine.model_switches.lock().unwrap(), vec!["fable".to_string()]);
    assert_eq!(host.engine.delivered_ids(), vec!["m1", "m2"]);
    assert!(host.spawned.lock().unwrap().is_empty());
    // Handed: the next pass plans nothing more for them.
    let after = Pass::new(vec![cleared], queued)
        .live("sess-1", host.deps.live.live_views().remove("sess-1").unwrap())
        .run();
    assert!(after.is_empty(), "{after:?}");
}

// ---- EXP-1252: a row naming another device releases its engine ----

#[test]
fn a_live_engine_whose_row_names_another_device_is_released_never_killed() {
    let pass = Pass::new(
        vec![
            session("s1", "queued", "dev-2", "2026-10-01T00:00:00Z"),
            session("s2", "ended", "dev-2", "2026-10-01T00:00:00Z"),
        ],
        vec![message("m1", "s1", "2026-10-02T00:00:01Z")],
    )
    .live("s1", LiveView::default())
    .live("s2", LiveView::default());
    assert_eq!(
        pass.run(),
        vec![
            PickupAction::Release { session_id: "s1".to_string() },
            PickupAction::Release { session_id: "s2".to_string() },
        ]
    );
}

/// #EXP-1909: a Kill or a Release whose engine is still running (a live
/// turn gets `steer::STOP_GRACE`) keeps the entry and its claim until the
/// engine is done. A row revived meanwhile starts nothing and hands the
/// dying engine nothing: no second engine beside the first.
#[test]
fn a_killed_engine_keeps_its_entry_and_claim_until_it_is_done() {
    for (action, outcome) in [
        (PickupAction::Kill { session_id: "s1".to_string() }, KILL_OUTCOME),
        (PickupAction::Release { session_id: "s1".to_string() }, RELEASED_OUTCOME),
    ] {
        let dir = temp_dir("pickup-ending");
        let host = host("http://127.0.0.1:9", &dir.0, |_| {});
        let engine = Arc::new(FakeEngine::default());
        engine.lingers.store(true, Ordering::SeqCst);
        let claim = ClaimLock::try_acquire(&dir.0, "s1").unwrap();
        assert!(claim.is_some());
        host.deps.live.insert("s1", engine.clone(), claim);
        execute(&action, &host.deps).unwrap();
        execute(&action, &host.deps).unwrap();
        assert_eq!(*engine.killed.lock().unwrap(), Some(outcome));
        assert_eq!(engine.kills.load(Ordering::SeqCst), 1, "asked once");
        assert!(host.deps.live.contains_live("s1"), "the engine still runs: its entry stays");
        assert!(ClaimLock::try_acquire(&dir.0, "s1").unwrap().is_none(), "and so does its claim");

        // The row is revived in place with a new message.
        let sessions = vec![session("s1", "idle", DEV, "2026-10-01T00:00:00Z")];
        let messages = vec![message("m1", "s1", "2026-10-02T00:00:00Z")];
        let run = |live: &HashMap<String, LiveView>| {
            plan(PickupInput {
                device_id: DEV,
                sessions: &sessions,
                messages: &messages,
                live,
                in_flight: &HashSet::new(),
                revive_held: &HashSet::new(),
                wall_due: &HashSet::new(),
                moves: &[],
                member_inputs: &MemberInputs::default(),
                sessions_complete: true,
            })
        };
        assert_eq!(run(&host.deps.live.live_views()), Vec::new(), "nothing while it ends");
        assert!(host.deps.live.release_idle(std::time::Instant::now(), std::time::Duration::ZERO).is_empty());

        engine.done.store(true, Ordering::SeqCst);
        assert_eq!(host.deps.live.prune(), vec!["s1".to_string()]);
        assert!(ClaimLock::try_acquire(&dir.0, "s1").unwrap().is_some());
        assert!(matches!(run(&host.deps.live.live_views()).as_slice(), [PickupAction::Resume { .. }]));
    }
}

#[test]
fn release_kills_the_engine_with_the_released_outcome() {
    let dir = temp_dir("pickup-release");
    let host = host("http://127.0.0.1:9", &dir.0, |_| {});
    let engine = Arc::new(FakeEngine::default());
    host.deps.live.insert("s1", engine.clone(), None);
    execute(&PickupAction::Release { session_id: "s1".to_string() }, &host.deps).unwrap();
    assert_eq!(*engine.killed.lock().unwrap(), Some(RELEASED_OUTCOME));
    assert!(host.deps.live.get("s1").is_none());
}

/// #EDE-97 (`clearTree.claimCases`): at its claim the device keys a
/// keyless root and re-seals the session's plaintext first message
/// (`sessions.resealTarget` -> `sessions.reseal`, the body sealed to the
/// tree's key); a clear root is never keyed nor re-sealed.
#[test]
fn a_claim_keys_the_root_and_reseals_its_plaintext_first_message() {
    use crate::sealing::{self, test_support};
    let _serial = test_support::serial();
    let fake = test_support::install_fake();
    let (base, requests) = canned_server_recording(vec![
        (200, r#"{"result":{"data":{"messageId":"m-first","body":"Review the login page."}}}"#.to_string()),
        (200, r#"{"result":{"data":{"txid":"3"}}}"#.to_string()),
    ]);
    let trpc: Arc<dyn WorkSink> = Arc::new(api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into()))));
    let row = WorkItem { root_id: Some("rs-root".into()), ..session("rs-root", "queued", DEV, "2026-10-01T00:00:00Z") };
    key_and_reseal_at_claim(&trpc, &row, DEV);
    assert_eq!(fake.created.lock().unwrap().as_slice(), ["rs-root"]);
    assert_eq!(procedures(&requests), vec!["sessions.resealTarget", "sessions.reseal"]);
    let reseal = requests.lock().unwrap()[1].clone();
    assert!(reseal.contains(r#""messageId":"m-first""#) && reseal.contains(r#""deviceId":"dev-1""#), "{reseal}");
    assert!(!reseal.contains("Review the login page."), "{reseal}");
    let start = reseal.find("exp-sealed:").expect("a body envelope");
    let body = &reseal[start..start + reseal[start..].find('"').unwrap()];
    assert_eq!(sealing::open_body_text("rs-root", body).as_deref(), Some("Review the login page."));

    // A clear root (an outside MCP client's): no key, no re-seal, no call.
    let (base, requests) = canned_server_recording(vec![]);
    let trpc: Arc<dyn WorkSink> = Arc::new(api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into()))));
    let clear = WorkItem { root_id: Some("rs-clear".into()), clear_tree: true, ..session("rs-clear", "queued", DEV, "2026-10-01T00:00:00Z") };
    key_and_reseal_at_claim(&trpc, &clear, DEV);
    assert_eq!(fake.created.lock().unwrap().as_slice(), ["rs-root"]);
    assert!(requests.lock().unwrap().is_empty());

    // Nothing to re-seal: one query, no write.
    let (base, requests) = canned_server_recording(vec![(200, r#"{"result":{"data":null}}"#.to_string())]);
    let trpc: Arc<dyn WorkSink> = Arc::new(api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into()))));
    key_and_reseal_at_claim(&trpc, &row, DEV);
    assert_eq!(procedures(&requests), vec!["sessions.resealTarget"]);
    sealing::uninstall();
}

/// #EXP-1959 (b): a daemon boots with a queued trigger session and
/// claims it before its install registered. The claim waits for the
/// coming key holder; past the wait its keying and re-seal are HELD,
/// nothing reaches the server, and the agent's first reply (no holder
/// yet) fails instead of posting. Once the holder is up, that reply's
/// seal runs the held work FIRST: the root is keyed, the plaintext first
/// message re-sealed (`sessions.resealTarget` -> `sessions.reseal`),
/// then the reply is sealed to the same key.
#[test]
fn a_claim_before_the_key_holder_registers_reseals_before_the_first_reply() {
    use crate::sealing::{self, test_support, SealError};
    let _serial = test_support::serial();
    sealing::uninstall();
    sealing::expect_service(true);
    sealing::set_service_wait(std::time::Duration::from_millis(60));
    const ROOT: &str = "3c9e2f71-5a0b-4d8e-b6c4-17f2a9e0d853";
    let (base, requests) = canned_server_recording(vec![
        (200, r#"{"result":{"data":{"messageId":"0b7d4e2a-91c3-4f6e-a8d5-2e6f1c9b7a04","body":"Triage the new issues on the board."}}}"#.to_string()),
        (200, r#"{"result":{"data":{"txid":"41"}}}"#.to_string()),
    ]);
    let trpc: Arc<dyn WorkSink> = Arc::new(api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into()))));
    let row = WorkItem { root_id: Some(ROOT.into()), ..session(ROOT, "queued", DEV, "2026-11-18T07:00:00Z") };

    key_and_reseal_at_claim(&trpc, &row, DEV);
    assert!(sealing::claim_held(ROOT));
    assert!(requests.lock().unwrap().is_empty());
    assert_eq!(sealing::seal_body_for_session(ROOT, "Labelled 3 issues."), Err(SealError::NotReady));
    assert!(sealing::claim_held(ROOT) && requests.lock().unwrap().is_empty());

    // The late holder registers.
    let fake = test_support::install_fake();
    fake.roots.lock().unwrap().insert(ROOT.into(), ROOT.into());
    let reply = sealing::seal_body_for_session(ROOT, "Labelled 3 issues.").unwrap();
    assert!(!sealing::claim_held(ROOT));
    assert_eq!(fake.created.lock().unwrap().as_slice(), [ROOT]);
    assert_eq!(procedures(&requests), vec!["sessions.resealTarget", "sessions.reseal"]);
    let reseal = requests.lock().unwrap()[1].clone();
    assert!(!reseal.contains("Triage the new issues"), "{reseal}");
    let start = reseal.find("exp-sealed:").expect("a body envelope");
    let body = &reseal[start..start + reseal[start..].find('"').unwrap()];
    assert_eq!(sealing::open_body_text(ROOT, body).as_deref(), Some("Triage the new issues on the board."));
    assert_eq!(sealing::open_body_text(ROOT, &reply).as_deref(), Some("Labelled 3 issues."));
    // Ran once: the next reply makes no call.
    sealing::seal_body_for_session(ROOT, "Done.").unwrap();
    assert_eq!(requests.lock().unwrap().len(), 2);

    sealing::uninstall();
    sealing::expect_service(false);
    sealing::set_service_wait(sealing::SERVICE_WAIT);
}

/// #EXP-1959 (b): a holder that registers within the wait keys and
/// re-seals at the claim itself; nothing is held.
#[test]
fn a_claim_waits_for_a_key_holder_still_coming_up() {
    use crate::sealing::{self, test_support};
    let _serial = test_support::serial();
    sealing::uninstall();
    sealing::expect_service(true);
    sealing::set_service_wait(std::time::Duration::from_secs(10));
    const ROOT: &str = "8e41d0b6-2c7f-4a95-9d13-6b0e5f8c2a77";
    let (base, requests) = canned_server_recording(vec![
        (200, r#"{"result":{"data":{"messageId":"5f2a8c1e-0d4b-4e79-b3a6-91c7e2d0f458","body":"Write the weekly summary."}}}"#.to_string()),
        (200, r#"{"result":{"data":{"txid":"7"}}}"#.to_string()),
    ]);
    let trpc: Arc<dyn WorkSink> = Arc::new(api::trpc::TrpcClient::new(&base, Arc::new(api::StaticToken("t".into()))));
    let row = WorkItem { root_id: Some(ROOT.into()), ..session(ROOT, "queued", DEV, "2026-11-18T07:00:00Z") };
    let holder = std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(200));
        test_support::install_fake()
    });
    key_and_reseal_at_claim(&trpc, &row, DEV);
    let fake = holder.join().unwrap();
    assert!(!sealing::claim_held(ROOT));
    assert_eq!(fake.created.lock().unwrap().as_slice(), [ROOT]);
    assert_eq!(procedures(&requests), vec!["sessions.resealTarget", "sessions.reseal"]);

    sealing::uninstall();
    sealing::expect_service(false);
    sealing::set_service_wait(sealing::SERVICE_WAIT);
}

/// #EXP-2589: replays `packages/eagent/fixtures/coalesce.json` (the bus
/// burst hold) and checks the constants match it.
#[test]
fn bus_bursts_coalesce_as_the_fixture_says() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../../packages/eagent/fixtures/coalesce.json")).unwrap();
    let settle = fixture["settleMs"].as_i64().unwrap();
    let max = fixture["maxMs"].as_i64().unwrap();
    assert_eq!(BUS_SETTLE.as_millis() as i64, settle);
    assert_eq!(BUS_MAX.as_millis() as i64, max);
    for case in fixture["cases"].as_array().unwrap() {
        let lines: Vec<(BurstAuthor, i64)> = case["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                let author = match m["author"].as_str().unwrap() {
                    "person" => BurstAuthor::Person,
                    "bus" => BurstAuthor::Bus,
                    _ => BurstAuthor::System,
                };
                (author, m["at"].as_i64().unwrap() * 1000)
            })
            .collect();
        let got = burst_hold_until(&lines, case["busy"].as_bool().unwrap(), case["now"].as_i64().unwrap() * 1000, settle, max);
        let want = case["holdUntil"].as_i64().map(|s| s * 1000);
        assert_eq!(got, want, "{}", case["name"]);
    }
}

/// #EXP-2589: an idle row's bus-only Resume is held (and due within the
/// settle window); a person's message in the queue goes at once.
#[test]
fn drop_bus_bursts_holds_an_idle_bus_only_queue() {
    let mut idle = WorkItem { id: "s-burst".into(), ..Default::default() };
    idle.busy = false;
    let bus = WorkMessage {
        id: "m-bus-1".into(),
        session_id: "s-burst".into(),
        author_session_id: Some("child".into()),
        author_kind: Some("agent".into()),
        ..Default::default()
    };
    let mut actions = vec![PickupAction::Resume { session: idle.clone(), messages: vec![bus.clone()] }];
    let wait = drop_bus_bursts(&mut actions, std::slice::from_ref(&idle)).expect("held");
    assert!(actions.is_empty());
    assert!(wait <= BUS_SETTLE);
    let person = WorkMessage {
        id: "m-person-1".into(),
        session_id: "s-burst".into(),
        author_kind: Some(domain::contract::MESSAGE_AUTHOR_KIND_USER.into()),
        ..Default::default()
    };
    let mut actions = vec![PickupAction::Resume { session: idle.clone(), messages: vec![bus, person] }];
    assert_eq!(drop_bus_bursts(&mut actions, std::slice::from_ref(&idle)), None);
    assert_eq!(actions.len(), 1);
}

/// #EXP-2582 (device-doctor.json `saturated`): a saturated device starts no
/// engine; each held session is told once per saturation, and the starts go
/// by themselves once it has room.
#[test]
fn engine_starts_wait_while_saturated() {
    let deliver = || PickupAction::Deliver { session_id: "live".into(), messages: vec![message("m", "live", "1")] };
    let launch = || PickupAction::Launch { session: session("q", "queued", "d", "1") };
    let resume = || PickupAction::Resume { session: session("r", "idle", "d", "1"), messages: vec![message("m2", "r", "2")] };
    let all = || vec![launch(), resume(), deliver()];
    let reading = crate::lane_queue::SaturatedReading {
        why: crate::lane_queue::lanes::Saturated::Disk,
        free_gb: 21.4,
        floor_gb: 30.,
        slice: None,
    };
    let reason = saturated_reason(&reading);
    assert_eq!(reason, "This device is saturated (Held · 21 GB free, needs 30 GB): this session starts by itself once there is room.");
    let mut told = HashSet::new();
    let mut actions = all();
    let tell = hold_for_saturated(&mut told, &mut actions, Some(&reason));
    assert_eq!(actions, vec![deliver()]);
    assert_eq!(tell, vec![("q".to_string(), reason.clone()), ("r".to_string(), reason.clone())]);
    let mut actions = all();
    assert!(hold_for_saturated(&mut told, &mut actions, Some(&reason)).is_empty(), "told once");
    assert_eq!(actions, vec![deliver()]);
    let mut actions = all();
    assert!(hold_for_saturated(&mut told, &mut actions, None).is_empty());
    assert_eq!(actions, all(), "room again: they go");
    let mut actions = all();
    assert_eq!(hold_for_saturated(&mut told, &mut actions, Some(&reason)).len(), 2, "a new saturation tells again");
}
