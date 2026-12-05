//! #EXP-2493 (P5a): agent-settings.json, dock.json and prompts.json replayed
//! THROUGH the settings group's exports (records in, records out).

use serde_json::{json, Value};

use crate::agent_settings::*;
use crate::dock::*;
use crate::prompts::*;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/domain-contract/fixtures/");

fn fixture(name: &str) -> Value {
    let path = format!("{FIXTURES}{name}");
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{path}: {err}"))).expect("fixture parses")
}

fn s(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

fn cases<'a>(value: &'a Value, path: &str) -> &'a Vec<Value> {
    let mut at = value;
    for key in path.split('.') {
        at = &at[key];
    }
    let cases = at.as_array().unwrap_or_else(|| panic!("{path} is a list"));
    assert!(!cases.is_empty(), "{path} has cases");
    cases
}

// ── agent settings ───────────────────────────────────────────────────────

fn run_of(run: &Value) -> Option<DcTriggerRun> {
    run.as_object()?;
    Some(DcTriggerRun {
        agent: s(&run["agent"]),
        records: run["records"].is_object(),
        records_op: s(&run["records"]["op"]),
        records_kind: s(&run["records"]["kind"]),
        action: s(&run["action"]),
        upstream: s(&run["upstream"]),
        tool: s(&run["tool"]),
    })
}

fn trigger_of(trigger: &Value) -> DcAgentTrigger {
    DcAgentTrigger {
        id: s(&trigger["id"]),
        enabled: trigger["enabled"].as_bool().unwrap_or(true),
        kind: match trigger["kind"].as_str() {
            Some("event") => DcTriggerKind::Event,
            Some("record") => DcTriggerKind::Record,
            Some("webhook") => DcTriggerKind::Webhook,
            _ => DcTriggerKind::Schedule,
        },
        cron: s(&trigger["cron"]),
        tz: s(&trigger["tz"]),
        name: s(&trigger["name"]),
        record: s(&trigger["record"]),
        op: s(&trigger["op"]),
        preset: s(&trigger["preset"]),
        run: run_of(&trigger["run"]),
    }
}

fn triggers_of(value: &Value) -> Vec<DcAgentTrigger> {
    value.as_array().unwrap().iter().map(trigger_of).collect()
}

fn trigger_json(trigger: &DcAgentTrigger) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(id) = &trigger.id {
        out.insert("id".into(), json!(id));
    }
    out.insert("kind".into(), json!("schedule"));
    out.insert("cron".into(), json!(trigger.cron));
    out.insert("preset".into(), json!(trigger.preset));
    out.insert("enabled".into(), json!(trigger.enabled));
    if let Some(tz) = &trigger.tz {
        out.insert("tz".into(), json!(tz));
    }
    Value::Object(out)
}

#[test]
fn agent_settings_spec_reads_the_fixture() {
    let f = fixture("agent-settings.json");
    let spec = agent_settings_spec().unwrap();
    assert_eq!(spec.copy.title, text(&f["copy"]["title"]));
    assert_eq!(spec.copy.event_names.len(), f["copy"]["events"].as_object().unwrap().len());
    for (name, sentence) in spec.copy.event_names.iter().zip(&spec.copy.event_texts) {
        assert_eq!(sentence, f["copy"]["events"][name].as_str().unwrap());
    }
    assert_eq!(spec.copy.record_op_keys, vec!["create", "delete", "update"]);
    assert_eq!(spec.fields.len(), f["fields"].as_array().unwrap().len());
    assert!(spec.fields.iter().any(|field| field.owner_only));
    assert_eq!(spec.test_id_page, text(&f["testIds"]["page"]));
    assert_eq!(spec.picks.mcp_id, text(&f["mcpRow"]["id"]));
    assert_eq!(spec.picks.mcp_max, f["mcpRow"]["max"].as_i64().unwrap());
    assert_eq!(spec.picks.lead_no_assistant, text(&f["lead"]["copy"]["noAssistant"]));
    assert_eq!(spec.picks.coordinator_test_id, text(&f["coordinator"]["testIds"]["row"]));
    assert_eq!(spec.assistant.schedules.len(), f["assistant"]["schedules"].as_array().unwrap().len());
    assert_eq!(spec.assistant.default_schedule, text(&f["assistant"]["defaultSchedule"]));
    assert_eq!(spec.voice.clip_accept, strings(&f["voice"]["clipUpload"]["accept"]));
    assert_eq!(spec.voice.wake_max_listeners, f["voice"]["wake"]["maxListeners"].as_i64().unwrap());
    assert_eq!(spec.voice.error_wake_clash, text(&f["voice"]["wake"]["copy"]["errors"]["wakeClash"]));
}

#[test]
fn agent_trigger_cases_replay_through_the_binding() {
    let f = fixture("agent-settings.json");
    for (path, detail) in [("summaryCases", false), ("detailCases", true)] {
        for case in cases(&f, path) {
            let texts = agent_trigger_texts(vec![trigger_of(&case["trigger"])]).unwrap();
            if detail {
                assert_eq!(texts[0].detail, s(&case["expected"]), "{case}");
            } else {
                assert_eq!(texts[0].summary, text(&case["expected"]), "{case}");
            }
        }
    }
}

#[test]
fn agent_check_in_cases_replay_through_the_binding() {
    let f = fixture("agent-settings.json");
    for case in cases(&f, "checkIn.checkInCases") {
        assert_eq!(agent_check_in(triggers_of(&case["triggers"])).unwrap().value, text(&case["expected"]), "{}", case["name"]);
    }
    for case in cases(&f, "checkIn.listedCases") {
        let triggers = triggers_of(&case["triggers"]);
        let listed: Vec<String> =
            agent_check_in(triggers.clone()).unwrap().listed.iter().map(|i| triggers[*i as usize].id.clone().unwrap()).collect();
        assert_eq!(listed, strings(&case["expected"]), "{}", case["name"]);
    }
    for case in cases(&f, "checkIn.withCheckInCases") {
        let stored = case["triggers"].as_array().unwrap();
        let edit = agent_with_check_in(triggers_of(&case["triggers"]), text(&case["preset"]), s(&case["tz"])).unwrap();
        let mut got: Vec<Value> = edit.front.iter().map(trigger_json).collect();
        got.extend(edit.kept.iter().map(|i| stored[*i as usize].clone()));
        assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn agent_form_account_and_runs_on_replay_through_the_binding() {
    let f = fixture("agent-settings.json");
    for case in cases(&f, "validationCases") {
        let form = &case["form"];
        let errors = agent_validate_form(text(&form["name"]), s(&form["deviceId"]), text(&form["instructions"])).unwrap();
        let got: Vec<Value> = errors.iter().map(|e| json!({"field": e.field, "message": e.message})).collect();
        assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
    }
    for case in cases(&f, "accountValueCases") {
        let input = &case["input"];
        let options: Vec<DcAccountOption> = input["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| DcAccountOption {
                id: text(&o["id"]),
                agent: text(&o["agent"]),
                email: text(&o["email"]),
                is_last_used: o["isLastUsed"].as_bool().unwrap(),
            })
            .collect();
        let got = agent_account_value(options.clone(), s(&input["account"]), s(&input["cli"]))
            .unwrap()
            .map(|i| json!({"agent": options[i as usize].agent, "email": options[i as usize].email}))
            .unwrap_or(Value::Null);
        assert_eq!(got, case["expected"], "{}", case["name"]);
    }
    for case in cases(&f, "assistant.runsOnRowCases") {
        let devices: Vec<DcRunsOnDevice> = case["devices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| DcRunsOnDevice { device_id: text(&d["deviceId"]), kind: s(&d["kind"]), online: d["online"].as_bool().unwrap() })
            .collect();
        let rows = agent_runs_on_rows(devices, s(&case["boundId"]), case["assistant"].as_bool().unwrap()).unwrap();
        let got: Vec<Value> = rows.iter().map(|r| json!({"id": r.id, "description": r.description, "disabled": r.disabled})).collect();
        assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
    }
    for case in cases(&f, "assistant.modelValueCases") {
        let input = &case["input"];
        assert_eq!(agent_model_value(s(&input["model"]), s(&input["cli"])).unwrap(), text(&case["expected"]), "{}", case["name"]);
    }
    for case in cases(&f, "mcpValueCases") {
        assert_eq!(agent_mcp_servers_value(strings(&case["names"])).unwrap(), text(&case["expected"]), "{}", case["name"]);
    }
}

fn agent_ref(agent: &Value) -> DcAgentRef {
    DcAgentRef {
        id: text(&agent["id"]),
        team_id: s(&agent["teamId"]),
        name: text(&agent["name"]),
        role: s(&agent["role"]),
        owner_id: s(&agent["ownerId"]),
        sort_order: agent["sortOrder"].as_f64().unwrap_or(0.0),
    }
}

fn refs(value: &Value) -> Vec<DcAgentRef> {
    value.as_array().unwrap().iter().map(agent_ref).collect()
}

fn ids(agents: &[DcAgentRef], order: &[u32]) -> Vec<String> {
    order.iter().map(|i| agents[*i as usize].id.clone()).collect()
}

#[test]
fn agent_orders_replay_through_the_binding() {
    let f = fixture("agent-settings.json");
    for case in cases(&f, "assistant.orderCases") {
        let agents = refs(&case["agents"]);
        assert_eq!(ids(&agents, &agent_ordered(agents.clone(), s(&case["me"])).unwrap()), strings(&case["expected"]));
    }
    for case in cases(&f, "assistant.teamAgentsCases") {
        let agents = refs(&case["agents"]);
        let order = agent_in_team(agents.clone(), text(&case["teamId"]), strings(&case["teamIds"]), s(&case["me"])).unwrap();
        assert_eq!(ids(&agents, &order), strings(&case["expected"]), "{}", case["name"]);
    }
    for case in cases(&f, "assistant.teamPicks.pickAgentCases") {
        let got = agent_pick(refs(&case["agents"]), text(&case["teamId"]), strings(&case["teamIds"]), s(&case["me"]), s(&case["pageAgentId"]));
        assert_eq!(got.unwrap(), s(&case["expected"]), "{}", case["name"]);
    }
    for case in cases(&f, "assignee.optionCases") {
        let agents = refs(&case["input"]["agents"]);
        let mut got = vec!["unassigned".to_string()];
        got.extend(case["input"]["members"].as_array().unwrap().iter().map(|m| format!("user:{}", text(&m["id"]))));
        got.extend(ids(&agents, &agent_assignee_order(agents.clone()).unwrap()).into_iter().map(|id| format!("agent:{id}")));
        assert_eq!(got, strings(&case["expected"]), "{}", case["name"]);
    }
    for case in cases(&f, "lead.optionCases") {
        let members: Vec<DcMemberRef> = case["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| DcMemberRef { id: text(&m["userId"]), name: s(&m["name"]), email: None })
            .collect();
        let mut got = vec!["none".to_string()];
        got.extend(agent_lead_order(members.clone()).unwrap().iter().map(|i| members[*i as usize].id.clone()));
        assert_eq!(got, strings(&case["expected"]), "{}", case["name"]);
    }
    for case in cases(&f, "assistant.chatTeams.memberCases") {
        let members: Vec<DcMemberRef> = case["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| DcMemberRef { id: text(&m["id"]), name: s(&m["name"]), email: s(&m["email"]) })
            .collect();
        let got: Vec<String> = agent_chat_member_order(members.clone()).unwrap().iter().map(|i| members[*i as usize].id.clone()).collect();
        assert_eq!(got, strings(&case["expected"]), "{}", case["name"]);
    }
    for case in cases(&f, "assistant.chatTeams.cases") {
        let picked = case["pickedTeamIds"].as_array().map(|_| strings(&case["pickedTeamIds"]));
        let got = agent_chat_teams(s(&case["ownTeamId"]), strings(&case["syncedTeamIds"]), picked).unwrap();
        assert_eq!(got, strings(&case["expected"]), "{}", case["name"]);
    }
}

fn voice_of(voice: &Value) -> DcAgentVoice {
    DcAgentVoice {
        language: s(&voice["language"]),
        clip_id: s(&voice["clipId"]),
        clip_name: s(&voice["clipName"]),
        transcript: s(&voice["transcript"]),
        wake_phrase: s(&voice["wakePhrase"]),
    }
}

fn member_of(member: &Value) -> DcMemberVoice {
    DcMemberVoice {
        language: text(&member["language"]),
        voice_file: text(&member["voiceFile"]),
        voice_transcript: text(&member["voiceTranscript"]),
        wake_phrase: text(&member["wakePhrase"]),
    }
}

fn wake_input(wake: &Value, case: &Value) -> DcWakeInput {
    let mut merged = wake["settings"].clone();
    for (key, value) in case["settings"].as_object().unwrap() {
        merged[key] = value.clone();
    }
    DcWakeInput {
        voice_device_id: s(&merged["voiceDeviceId"]),
        agent_id: s(&merged["agentId"]),
        wake_word: merged["wakeWord"].as_bool().unwrap(),
        wake_agent_ids: strings(&merged["wakeAgentIds"]),
        member: member_of(&merged),
        agents: wake["agents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| DcWakeAgent { id: text(&a["id"]), role: s(&a["role"]), name: text(&a["name"]), voice: voice_of(&a["voice"]) })
            .collect(),
    }
}

#[test]
fn agent_voice_and_wake_replay_through_the_binding() {
    let f = fixture("agent-settings.json");
    for case in cases(&f, "voice.voiceOfCases") {
        let agent = &case["agent"];
        let got = agent_voice_of(s(&agent["role"]), text(&agent["name"]), voice_of(&agent["voice"]), member_of(&case["member"])).unwrap();
        let clip = match got.clip {
            Some(DcVoiceClip::Attachment { attachment_id }) => json!({"kind": "attachment", "attachmentId": attachment_id}),
            Some(DcVoiceClip::Path { path }) => json!({"kind": "path", "path": path}),
            None => Value::Null,
        };
        let expected = &case["expected"];
        assert_eq!(got.language, text(&expected["language"]), "{}", case["name"]);
        assert_eq!(clip.is_null(), expected["clip"].is_null(), "{}", case["name"]);
        assert_eq!(got.clip_label, text(&expected["clipLabel"]), "{}", case["name"]);
        assert_eq!(got.transcript, text(&expected["transcript"]), "{}", case["name"]);
        assert_eq!(got.wake_phrase, text(&expected["wakePhrase"]), "{}", case["name"]);
    }
    let wake = &f["voice"]["wake"];
    for case in cases(&f, "voice.wake.listenersCases") {
        let got: Vec<Value> = agent_wake_listeners(wake_input(wake, case))
            .unwrap()
            .into_iter()
            .map(|l| json!({"agentId": l.agent_id, "phrase": l.phrase, "language": l.language}))
            .collect();
        assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
    }
    for case in cases(&f, "voice.wake.rowCases") {
        let input = wake_input(wake, case);
        let agent_id = text(&case["agentId"]);
        let row = agent_wake_row(input.clone(), agent_id.clone()).unwrap();
        assert_eq!(row.on, case["expected"]["on"].as_bool().unwrap(), "{}", case["name"]);
        assert_eq!(row.error, s(&case["expected"]["error"]), "{}", case["name"]);
        let listening = agent_wake_listeners(input).unwrap().iter().any(|l| l.agent_id == agent_id);
        assert_eq!(row.listening, listening, "{}", case["name"]);
    }
    for case in cases(&f, "voice.wake.toggleCases") {
        let got = agent_wake_toggle(wake_input(wake, case), text(&case["agentId"]), case["on"].as_bool().unwrap()).unwrap();
        let expected = &case["expected"];
        assert_eq!(got.wake_word, expected["wakeWord"].as_bool().unwrap(), "{}", case["name"]);
        assert_eq!(got.wake_agent_ids, strings(&expected["wakeAgentIds"]), "{}", case["name"]);
        let error = expected["error"].as_str().filter(|error| *error != "NOT_FOUND").map(str::to_string);
        assert_eq!(got.error, error, "{}", case["name"]);
    }
}

// ── dock ─────────────────────────────────────────────────────────────────

fn tint_of(value: &Value) -> DcDockTint {
    match value.as_str() {
        Some("plan") => DcDockTint::Plan,
        Some("question") => DcDockTint::Question,
        Some("warning") => DcDockTint::Warning,
        _ => DcDockTint::Muted,
    }
}

fn entries(value: &Value, id: &str, text_key: &str) -> Vec<DcDockEntry> {
    value
        .as_array()
        .map(|items| items.iter().map(|item| DcDockEntry { id: text(&item[id]), text: text(&item[text_key]) }).collect())
        .unwrap_or_default()
}

fn source_of(source: &Value) -> DcDockSource {
    let n = |key: &str| source[key].as_i64().unwrap_or(0);
    match source["kind"].as_str().unwrap() {
        kind @ ("plan" | "question") => DcDockSource::Ask {
            id: text(&source["id"]),
            plan: kind == "plan",
            text: text(&source["text"]),
            session_name: s(&source["sessionName"]),
            questions: n("questions"),
            created_at: n("createdAt"),
        },
        "tasks" => DcDockSource::Tasks {
            session_name: s(&source["sessionName"]),
            queue: source["queue"].as_object().map(|_| {
                let queue = &source["queue"];
                DcDockQueue {
                    todo_title: text(&queue["todo"]["title"]),
                    items: queue["todo"]["items"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|item| DcDockQueueItem { label: text(&item["label"]), description: s(&item["description"]) })
                        .collect(),
                    completed_title: s(&queue["completed"]["title"]),
                }
            }),
        },
        "queued" => DcDockSource::Queued { messages: entries(&source["messages"], "id", "text") },
        "watches" => DcDockSource::Watches {
            watches: entries(&source["watches"], "id", "label"),
            strip: source["strip"].as_object().map(|_| DcDockStrip {
                caption: text(&source["strip"]["caption"]),
                title: text(&source["strip"]["title"]),
                meta: s(&source["strip"]["meta"]),
            }),
        },
        "suggestions" => DcDockSource::Suggestions {
            id: text(&source["id"]),
            label: text(&source["label"]),
            caption: s(&source["caption"]),
            title: text(&source["title"]),
            open: n("open"),
        },
        "banner" => DcDockSource::Banner {
            id: text(&source["id"]),
            icon: text(&source["icon"]),
            label: text(&source["label"]),
            text: text(&source["text"]),
            tone: tint_of(&source["tone"]),
            action: s(&source["action"]),
        },
        other => panic!("source kind {other}"),
    }
}

fn kind_id(kind: DcDockKind) -> &'static str {
    match kind {
        DcDockKind::Plan => "plan",
        DcDockKind::Question => "question",
        DcDockKind::Tasks => "tasks",
        DcDockKind::Queued => "queued",
        DcDockKind::Watches => "watches",
        DcDockKind::Suggestions => "suggestions",
        DcDockKind::Banner => "banner",
    }
}

fn kind_of(value: &Value) -> DcDockKind {
    match value.as_str().unwrap() {
        "plan" => DcDockKind::Plan,
        "question" => DcDockKind::Question,
        "tasks" => DcDockKind::Tasks,
        "queued" => DcDockKind::Queued,
        "watches" => DcDockKind::Watches,
        "suggestions" => DcDockKind::Suggestions,
        _ => DcDockKind::Banner,
    }
}

fn tint_id(tint: DcDockTint) -> &'static str {
    match tint {
        DcDockTint::Plan => "plan",
        DcDockTint::Question => "question",
        DcDockTint::Muted => "muted",
        DcDockTint::Warning => "warning",
    }
}

fn row_json(row: &DcDockRow) -> Value {
    json!({
        "id": row.id, "kind": kind_id(row.kind), "tint": tint_id(row.tint), "icon": row.icon, "label": row.label,
        "caption": row.caption, "meta": row.meta, "title": row.title, "expandable": row.expandable, "action": row.action,
    })
}

#[test]
fn dock_cases_replay_through_the_binding() {
    let f = fixture("dock.json");
    for case in cases(&f, "rowCases") {
        let sources: Vec<DcDockSource> = case["sources"].as_array().unwrap().iter().map(source_of).collect();
        let rows = dock_rows(sources).unwrap();
        let got: Vec<Value> = rows.iter().map(row_json).collect();
        assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
    }
    for case in cases(&f, "cases") {
        let input = &case["input"];
        let cards: Vec<DcDockCard> = input["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| DcDockCard { id: text(&r["id"]), expandable: r["expandable"].as_bool().unwrap() })
            .collect();
        let layout = dock_layout(cards, input["expanded"].as_bool().unwrap(), s(&input["openId"])).unwrap();
        let expected = &case["expected"];
        let mode = match layout.mode {
            DcDockMode::None => "none",
            DcDockMode::Single => "single",
            DcDockMode::Pile => "pile",
            DcDockMode::Fanned => "fanned",
        };
        assert_eq!(mode, text(&expected["mode"]), "{}", case["name"]);
        assert_eq!(layout.front_id, s(&expected["frontId"]), "{}", case["name"]);
        assert_eq!(layout.open_id, s(&expected["openId"]), "{}", case["name"]);
        assert_eq!(layout.hidden, expected["hidden"].as_i64().unwrap(), "{}", case["name"]);
    }
    for case in cases(&f, "autoOpenCases") {
        let cards: Vec<DcDockKindCard> =
            case["rowIds"].as_array().unwrap().iter().map(|r| DcDockKindCard { id: text(&r[0]), kind: kind_of(&r[1]) }).collect();
        assert_eq!(dock_auto_open(strings(&case["previous"]), cards).unwrap(), s(&case["expected"]), "{}", case["name"]);
    }
    for case in cases(&f, "suggestionCases") {
        let rows: Vec<DcDockSuggestionsRow> = case["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| DcDockSuggestionsRow { id: text(&r["id"]), header: text(&r["header"]), items: entries(&r["items"], "state", "title") })
            .collect();
        let got: Vec<Value> = dock_suggestion_sources(rows)
            .unwrap()
            .iter()
            .map(|source| match source {
                DcDockSource::Suggestions { id, label, caption, title, open } => {
                    json!({"kind": "suggestions", "id": id, "label": label, "caption": caption, "title": title, "open": open})
                }
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
    }
    for case in cases(&f, "chatQueueCases") {
        let candidates: Vec<DcChatQueueCandidate> = case["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| DcChatQueueCandidate {
                session_id: text(&c["sessionId"]),
                name: text(&c["name"]),
                root: c["root"].as_bool().unwrap(),
                ended: c["ended"].as_bool().unwrap(),
                active_at: c["activeAt"].as_i64(),
                open: c["open"].as_bool().unwrap(),
            })
            .collect();
        let got = dock_chat_dock_queue(candidates)
            .unwrap()
            .map(|q| json!({"sessionId": q.session_id, "sessionName": q.session_name}))
            .unwrap_or(Value::Null);
        assert_eq!(got, case["expected"], "{}", case["name"]);
    }
    let state = |value: &Value| match value.as_str().unwrap() {
        "open" => DcChildQueueState::Open,
        "closed" => DcChildQueueState::Closed,
        _ => DcChildQueueState::Unknown,
    };
    for case in cases(&f, "chatQueueProbeCases") {
        let children: Vec<DcChatQueueProbe> = case["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| DcChatQueueProbe { session_id: text(&c["sessionId"]), active_at: c["activeAt"].as_i64(), state: state(&c["state"]) })
            .collect();
        assert_eq!(dock_chat_queue_probe(case["rootOpen"].as_bool().unwrap(), children).unwrap(), s(&case["expected"]), "{}", case["name"]);
    }
    for case in cases(&f, "childStateCases") {
        let stream = case["stream"].as_object().map(|_| DcChildStream {
            phase: match case["stream"]["phase"].as_str().unwrap() {
                "connecting" => DcChildStreamPhase::Connecting,
                "live" => DcChildStreamPhase::Live,
                "starting" => DcChildStreamPhase::Starting,
                "closed" => DcChildStreamPhase::Closed,
                _ => DcChildStreamPhase::Ended,
            },
            replayed: case["stream"]["replayed"].as_bool().unwrap(),
            attached_ms: case["stream"]["attachedMs"].as_i64().unwrap(),
        });
        let got = dock_chat_queue_child_state(case["open"].as_bool().unwrap(), case["remembered"].as_bool().unwrap(), stream).unwrap();
        assert_eq!(got, state(&case["state"]), "{}", case["name"]);
    }
    let spec = dock_spec().unwrap();
    assert_eq!(spec.order, strings(&f["order"]));
    assert_eq!(spec.auto_open_grace_ms, f["autoOpenGraceMs"].as_i64().unwrap());
    assert_eq!(spec.probe_deadline_ms, f["probeDeadlineMs"].as_i64().unwrap());
    assert_eq!(spec.closed_queue_ttl_ms, f["closedQueueTtlMs"].as_i64().unwrap());
    assert_eq!(spec.queued_many, text(&f["copy"]["queued"]["many"]));
    assert_eq!(spec.stack_visible, f["stack"]["visible"].as_i64().unwrap());
    assert_eq!(spec.stack_scale_step, f["stack"]["scaleStep"].as_f64().unwrap());
    assert_eq!(spec.stack_peek, f["stack"]["peek"].as_f64().unwrap());
}

// ── prompts ──────────────────────────────────────────────────────────────

fn role_key(role: DcPromptRole) -> &'static str {
    match role {
        DcPromptRole::Cancel => "cancel",
        DcPromptRole::Default => "default",
        DcPromptRole::Primary => "primary",
        DcPromptRole::Destructive => "destructive",
        DcPromptRole::QuietDestructive => "quietDestructive",
    }
}

#[test]
fn prompt_specs_match_the_fixture_through_the_binding() {
    let f = fixture("prompts.json");
    let prompts = f["prompts"].as_object().unwrap();
    let specs = prompts_specs().unwrap();
    assert_eq!(specs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), prompts.keys().map(String::as_str).collect::<Vec<_>>());
    for spec in &specs {
        let entry = &prompts[&spec.id];
        for (key, template) in spec.copy_keys.iter().zip(&spec.copy_texts) {
            assert_eq!(template, entry[key].as_str().unwrap(), "{} {key}", spec.id);
        }
        let actions: Vec<Value> = spec.actions.iter().map(|a| json!({"id": a.id, "label": a.label, "role": role_key(a.role)})).collect();
        assert_eq!(Value::Array(actions), entry["actions"], "{}", spec.id);
        assert_eq!(spec.focus, text(&entry["focus"]), "{}", spec.id);
    }
}

#[test]
fn prompts_render_through_the_binding() {
    use DcPromptRequest as R;
    let one = prompts_render(R::DeleteIssues { count: 1 }).unwrap();
    assert_eq!(one.title, "Move 1 issue to trash?");
    let many = prompts_render(R::DeleteIssues { count: 3 }).unwrap();
    assert_eq!(many.title, "Move 3 issues to trash?");
    assert_eq!(many.focus, "cancel");
    let merge = prompts_render(R::MergeIssuePr { number: None, issue_count: 2 }).unwrap();
    assert_eq!(merge.id, "merge-issue-pr");
    assert_eq!(prompts_render(R::RemovePasskey { name: Some("  ".into()) }).unwrap().title, prompts_render(R::RemovePasskey { name: None }).unwrap().title);
    let consent = prompts_render(R::ExponentialUiConsent { tool: "exponential_pr".into(), destructive: true }).unwrap();
    assert_eq!(consent.actions.iter().find(|a| a.id == "allow").unwrap().role, DcPromptRole::Destructive);
    assert!(prompts_destructive_tool("exponential_issues".into(), Some("delete".into())).unwrap());
    assert!(!prompts_destructive_tool("exponential_sessions_send".into(), Some("endless".into())).unwrap());
    let fill = prompts_render(R::DeleteIssue { identifier: "{identifier}".into() }).unwrap();
    assert_eq!(fill.title, "Move {identifier} to trash?");
}
