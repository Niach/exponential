use super::*;

// ── ClientFrame vectors — authored from protocol.ts zod schemas + the
// hub tests' literal frames (`hub.test.ts` sends exactly these shapes).

#[test]
fn online_serializes_the_device_id_alone() {
    // EXP-672 (PR #584): the relay stopped reading `deviceLabel` and the
    // EXP-253 `caps` array off this frame — presence is the deviceId →
    // socket map, and every start gate reads the persisted `devices` row
    // `devices.register` writes. The frame carries exactly one field.
    assert_eq!(
        ClientFrame::Online { device_id: "dev-1" }.to_json(),
        r#"{"t":"online","deviceId":"dev-1"}"#
    );
}

#[test]
fn input_field_is_data_not_bytes() {
    // §8.1: the exact regression vector from the spec.
    assert_eq!(
        ClientFrame::Input { data: "x".into() }.to_json(),
        r#"{"t":"input","data":"x"}"#
    );
}

#[test]
fn bare_frames_serialize_tag_only() {
    // EXP-696: the relay's joinFrame REQUIRES the channel literal — a
    // bare `{"t":"join"}` fails its zod parse and is dropped in silence.
    assert_eq!(
        ClientFrame::join().to_json(),
        r#"{"t":"join","channel":"activity"}"#
    );
    assert_eq!(ClientFrame::Kill.to_json(), r#"{"t":"kill"}"#);
    assert_eq!(ClientFrame::Bye { outcome: None }.to_json(), r#"{"t":"bye"}"#);
    assert_eq!(
        ClientFrame::Bye {
            outcome: Some("exit:0")
        }
        .to_json(),
        r#"{"t":"bye","outcome":"exit:0"}"#
    );
}

#[test]
fn activity_frame_serializes_to_the_relay_schema() {
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::narration("Reading the file"),
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"narration","text":"Reading the file"},"seq":0}"#
    );
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::tool("Edit", Some("src/main.rs".into())),
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"tool","name":"Edit","detail":"src/main.rs"},"seq":0}"#
    );
    // detail is omitted when absent.
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::tool("TodoWrite", None),
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"tool","name":"TodoWrite"},"seq":0}"#
    );
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::diff("--- a\n+++ b\n"),
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"diff","diff":"--- a\n+++ b\n"},"seq":0}"#
    );
}

#[test]
fn user_message_and_question_serialize_to_the_relay_schema() {
    // EXP-78 kinds — tag snake_case, fields camelCase (`multiSelect`).
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::user_message("fix the login bug"),
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"user_message","text":"fix the login bug"},"seq":0}"#
    );
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::Question {
                text: "Which color?".into(),
                options: vec![
                    QuestionOption::new("Red", "1"),
                    QuestionOption::new("Blue", "2"),
                ],
                multi_select: Some(true),
                plan_mode: None,
                id: "toolu_01#0".into(),
                ask_id: None,
                index: None,
                total: None,
                header: None,
                at: None,
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"question","text":"Which color?","options":[{"label":"Red","key":"1"},{"label":"Blue","key":"2"}],"multiSelect":true,"id":"toolu_01#0"},"seq":0}"#
    );
    // multiSelect and planMode are omitted when absent.
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::Question {
                text: "Approve?".into(),
                options: vec![QuestionOption::new("Approve", "1")],
                multi_select: None,
                plan_mode: None,
                id: "toolu_02".into(),
                ask_id: None,
                index: None,
                total: None,
                header: None,
                at: None,
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"question","text":"Approve?","options":[{"label":"Approve","key":"1"}],"id":"toolu_02"},"seq":0}"#
    );
    // A plan-approval question carries the planMode marker (EXP-97).
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::Question {
                text: "The plan".into(),
                options: vec![QuestionOption::new("Approve — auto-accept edits", "1")],
                multi_select: None,
                plan_mode: Some(true),
                id: "toolu_03".into(),
                ask_id: None,
                index: None,
                total: None,
                header: None,
                at: None,
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"question","text":"The plan","options":[{"label":"Approve — auto-accept edits","key":"1"}],"planMode":true,"id":"toolu_03"},"seq":0}"#
    );
}

// ── EXP-249 (steer protocol v2) vectors ─────────────────────────────────

#[test]
fn question_carries_the_v2_identity_fields() {
    // Step 2 of a 3-question ask: id = `<tool_use_id>#<i>`, askId groups
    // the steps, header/description ride along.
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::Question {
                text: "Which color?".into(),
                options: vec![
                    QuestionOption {
                        label: "Red".into(),
                        key: "1".into(),
                        description: Some("warm".into()),
                        free_text: false,
                    },
                    QuestionOption::new("Blue", "2"),
                ],
                multi_select: Some(false),
                plan_mode: None,
                id: "toolu_01#1".into(),
                ask_id: Some("toolu_01".into()),
                index: Some(2),
                total: Some(3),
                header: Some("Color".into()),
                at: Some(1_751_500_000_000),
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"question","text":"Which color?","options":[{"label":"Red","key":"1","description":"warm"},{"label":"Blue","key":"2"}],"multiSelect":false,"id":"toolu_01#1","askId":"toolu_01","index":2,"total":3,"header":"Color","at":1751500000000},"seq":0}"#
    );
    // The final review/submit step: askId, no index/total.
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::Question {
                text: "Submit answers?".into(),
                options: vec![QuestionOption::new("Submit", "\r")],
                multi_select: None,
                plan_mode: None,
                id: "toolu_01#submit".into(),
                ask_id: Some("toolu_01".into()),
                index: None,
                total: None,
                header: None,
                at: None,
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"question","text":"Submit answers?","options":[{"label":"Submit","key":"\r"}],"id":"toolu_01#submit","askId":"toolu_01"},"seq":0}"#
    );
}

#[test]
fn resolution_and_ack_events_serialize() {
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::QuestionResolved {
                id: Some("toolu_01#0".into()),
                ask_id: Some("toolu_01".into()),
                answers: Some(vec!["Red".into()]),
                dismissed: None,
                at: None,
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"question_resolved","id":"toolu_01#0","askId":"toolu_01","answers":["Red"]},"seq":0}"#
    );
    // Dismissing retires EVERY card of the ask (id absent).
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::QuestionResolved {
                id: None,
                ask_id: Some("toolu_01".into()),
                answers: None,
                dismissed: Some(true),
                at: Some(1_751_500_000_000),
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"question_resolved","askId":"toolu_01","dismissed":true,"at":1751500000000},"seq":0}"#
    );
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::AnswerAck {
                id: "toolu_01#0".into(),
                ask_id: Some("toolu_01".into()),
                at: None,
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"answer_ack","id":"toolu_01#0","askId":"toolu_01"},"seq":0}"#
    );
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::AnswerAck {
                id: "plan-1".into(),
                ask_id: None,
                at: None,
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"answer_ack","id":"plan-1"},"seq":0}"#
    );
}

#[test]
fn subagent_permission_and_attributed_tool_serialize() {
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::Subagent {
                id: "agent_01".into(),
                agent_type: "explore".into(),
                status: SubagentStatus::Started,
                detail: Some("Map the steer crate".into()),
                at: None,
                tool_calls: None,
                // EXP-847: the spawning Agent call's `description`.
                title: Some("Audit the shape proxies".into()),
                workflow_id: None,
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"subagent","id":"agent_01","agentType":"explore","status":"started","detail":"Map the steer crate","title":"Audit the shape proxies"},"seq":0}"#
    );
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::Subagent {
                id: "agent_01".into(),
                agent_type: "explore".into(),
                status: SubagentStatus::Completed,
                detail: None,
                at: None,
                tool_calls: None,
                title: None,
                workflow_id: None,
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"subagent","id":"agent_01","agentType":"explore","status":"completed"},"seq":0}"#
    );
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::Tool {
                name: "Grep".into(),
                detail: Some("fn main".into()),
                id: None,
                tool_kind: None,
                subagent_id: Some("agent_01".into()),
                at: None,
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"tool","name":"Grep","detail":"fn main","subagentId":"agent_01"},"seq":0}"#
    );
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::Permission {
                tool: "Bash".into(),
                detail: Some("needs your permission".into()),
                at: None,
            },
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"permission","tool":"Bash","detail":"needs your permission"},"seq":0}"#
    );
}

#[test]
fn compaction_serializes_to_the_relay_schema_and_parses_back() {
    // EXP-724: `{kind, phase, trigger?, at?}` — trigger omitted when
    // unknown (codex), present verbatim when claude reports it.
    let started = ActivityEvent::compaction(CompactionPhase::Started, Some("manual"));
    assert_eq!(
        ClientFrame::Activity { event: started.clone(), seq: 0 }.to_json(),
        r#"{"t":"activity","event":{"kind":"compaction","phase":"started","trigger":"manual"},"seq":0}"#
    );
    let ended = ActivityEvent::compaction(CompactionPhase::Ended, None);
    assert_eq!(
        ClientFrame::Activity { event: ended.clone(), seq: 0 }.to_json(),
        r#"{"t":"activity","event":{"kind":"compaction","phase":"ended"},"seq":0}"#
    );
    // The viewer role reads them back (EXP-696) — a future trigger value
    // parses, an unknown phase does not.
    let parsed: ActivityEvent = serde_json::from_str(
        r#"{"kind":"compaction","phase":"started","trigger":"overflow","at":3}"#,
    )
    .unwrap();
    assert_eq!(
        parsed,
        ActivityEvent::Compaction {
            phase: CompactionPhase::Started,
            trigger: Some("overflow".into()),
            at: Some(3),
        }
    );
    assert!(serde_json::from_str::<ActivityEvent>(
        r#"{"kind":"compaction","phase":"paused"}"#
    )
    .is_err());
}

/// EXP-846: `tool_update`'s preview — `{kind, id, status?, diff?, at?,
/// preview?}`, the preview's own keys in the relay's zod order, and a
/// preview that named nothing is never published.
#[test]
fn a_tool_update_preview_serializes_to_the_relay_schema_and_parses_back() {
    let event = ActivityEvent::ToolUpdate {
        id: "tc-1".into(),
        status: Some(ToolUpdateStatus::Completed),
        script: None,
        diff: None,
        output: None,
        at: None,
        preview: Some(ToolPreview {
            id: Some("c0ffee".into()),
            identifier: Some("EXP-42".into()),
            title: Some("Fix the flicker".into()),
            url: Some("https://github.com/a/b/pull/7".into()),
            count: Some(3),
            status: Some("in_progress".into()),
            refs: vec![],
        }),
    };
    assert_eq!(
        ClientFrame::Activity { event: event.clone(), seq: 0 }.to_json(),
        r#"{"t":"activity","event":{"kind":"tool_update","id":"tc-1","status":"completed","preview":{"id":"c0ffee","identifier":"EXP-42","title":"Fix the flicker","url":"https://github.com/a/b/pull/7","count":3,"status":"in_progress"}},"seq":0}"#
    );
    // EXP-920: refs ride last, in the relay's key order, and a ref with
    // nothing but kind+id carries nothing else.
    let with_refs = ActivityEvent::ToolUpdate {
        id: "tc-1".into(),
        status: Some(ToolUpdateStatus::Completed),
        script: None,
        diff: None,
        output: None,
        at: None,
        preview: Some(ToolPreview {
            refs: vec![
                EntityRef {
                    kind: "list".into(),
                    id: "issue".into(),
                    identifier: None,
                    title: Some("issues".into()),
                    count: Some(2),
                },
                EntityRef {
                    kind: "issue".into(),
                    id: "i-1".into(),
                    identifier: Some("EXP-42".into()),
                    title: Some("Fix the flicker".into()),
                    count: None,
                },
                EntityRef::new("issue", "i-2"),
            ],
            ..ToolPreview::default()
        }),
    };
    assert_eq!(
        ClientFrame::Activity { event: with_refs.clone(), seq: 0 }.to_json(),
        r#"{"t":"activity","event":{"kind":"tool_update","id":"tc-1","status":"completed","preview":{"refs":[{"kind":"list","id":"issue","title":"issues","count":2},{"kind":"issue","id":"i-1","identifier":"EXP-42","title":"Fix the flicker"},{"kind":"issue","id":"i-2"}]}},"seq":0}"#
    );
    assert_eq!(
        serde_json::from_str::<ActivityEvent>(&serde_json::to_string(&with_refs).unwrap())
            .unwrap(),
        with_refs
    );
    assert_eq!(
        serde_json::from_str::<ActivityEvent>(
            r#"{"kind":"tool_update","id":"tc-1","status":"completed","preview":{"identifier":"EXP-42"}}"#
        )
        .unwrap(),
        ActivityEvent::ToolUpdate {
            id: "tc-1".into(),
            status: Some(ToolUpdateStatus::Completed),
            script: None,
            diff: None,
            output: None,
            at: None,
            preview: Some(ToolPreview {
                identifier: Some("EXP-42".into()),
                ..ToolPreview::default()
            }),
        }
    );
    // A pre-846 publisher sends no preview at all, and the shorthand
    // constructor keeps that byte-identical.
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::tool_update("tc-1", Some(ToolUpdateStatus::Failed), None),
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"tool_update","id":"tc-1","status":"failed"},"seq":0}"#
    );
    assert!(ToolPreview::default().is_empty());
    assert!(!ToolPreview { count: Some(0), ..ToolPreview::default() }.is_empty());
    // Every string is clamped to the relay's own cap.
    let clamped = ToolPreview {
        title: Some("x".repeat(TOOL_PREVIEW_TEXT_MAX + 10)),
        ..ToolPreview::default()
    }
    .clamp();
    assert_eq!(
        clamped.title.as_deref().map(|title| title.chars().count()),
        Some(TOOL_PREVIEW_TEXT_MAX)
    );
}

/// EXP-1279: a `script` call's settle carries its log as
/// `script: {count, elapsedMs, calls: [{tool, subject?, ok, ms?}], source?}`
/// — the exact keys the relay's zod and every client decode.
#[test]
fn a_script_log_rides_the_settle_in_the_relay_shape_and_parses_back() {
    let event = ActivityEvent::ToolUpdate {
        id: "tc-9".into(),
        status: Some(ToolUpdateStatus::Completed),
        diff: None,
        output: None,
        at: None,
        preview: None,
        script: Some(ScriptLog {
            count: Some(3),
            elapsed_ms: Some(3040),
            calls: vec![
                ScriptLogCall {
                    tool: "exponential.exponential_issues_get".into(),
                    subject: Some("EXP-1253".into()),
                    ok: true,
                    ms: Some(40),
                },
                ScriptLogCall { tool: "computer.screenshot".into(), subject: None, ok: false, ms: None },
            ],
            source: Some("return 1".into()),
        }),
    };
    let json = serde_json::to_string(&event).unwrap();
    assert_eq!(
        json,
        r#"{"kind":"tool_update","id":"tc-9","status":"completed","script":{"count":3,"elapsedMs":3040,"calls":[{"tool":"exponential.exponential_issues_get","subject":"EXP-1253","ok":true,"ms":40},{"tool":"computer.screenshot","ok":false}],"source":"return 1"}}"#
    );
    assert_eq!(serde_json::from_str::<ActivityEvent>(&json).unwrap(), event);
    // A log the host never got: the source alone.
    assert_eq!(
        serde_json::from_str::<ActivityEvent>(r#"{"kind":"tool_update","id":"tc-9","script":{"source":"x"}}"#)
            .unwrap(),
        ActivityEvent::ToolUpdate {
            id: "tc-9".into(),
            status: None,
            diff: None,
            output: None,
            at: None,
            preview: None,
            script: Some(ScriptLog { source: Some("x".into()), ..ScriptLog::default() }),
        }
    );
    // The redactor sees the source, every tool name and every subject.
    let mut event = event;
    assert_eq!(
        event.text_fields_mut().iter().map(|field| field.as_str()).collect::<Vec<_>>(),
        ["return 1", "exponential.exponential_issues_get", "EXP-1253", "computer.screenshot"]
    );
    // Clamped to the relay's caps before it leaves.
    let clamped = ScriptLog {
        calls: vec![
            ScriptLogCall { tool: "t".repeat(300), subject: Some("s".repeat(300)), ok: true, ms: None };
            SCRIPT_LOG_MAX_CALLS + 5
        ],
        source: Some("x".repeat(crate::wire::tool_output::TOOL_OUTPUT_MAX_BYTES + 10)),
        ..ScriptLog::default()
    }
    .clamp();
    assert_eq!(clamped.calls.len(), SCRIPT_LOG_MAX_CALLS);
    assert_eq!(clamped.calls[0].tool.len(), SCRIPT_TOOL_MAX);
    assert_eq!(clamped.calls[0].subject.as_ref().map(String::len), Some(TOOL_PREVIEW_TEXT_MAX));
    assert!(clamped.source.as_ref().unwrap().len() <= crate::wire::tool_output::TOOL_OUTPUT_MAX_BYTES);
    assert!(clamped.source.as_ref().unwrap().ends_with(crate::wire::activity::TRUNCATION_MARKER));
}

/// EXP-1279: `script` is a contract kind; a kind this build does not
/// know parses as `other` instead of dropping the whole row.
#[test]
fn the_script_tool_kind_parses_and_an_unknown_kind_reads_as_other() {
    assert_eq!(ToolKind::parse("script"), Some(ToolKind::Script));
    let row = serde_json::from_str::<ActivityEvent>(
        r#"{"kind":"tool","name":"mcp__codemode__exec","id":"tc-1","toolKind":"script"}"#,
    )
    .unwrap();
    assert!(matches!(row, ActivityEvent::Tool { tool_kind: Some(ToolKind::Script), .. }));
    let future = serde_json::from_str::<ActivityEvent>(
        r#"{"kind":"tool","name":"Teleport","id":"tc-2","toolKind":"teleport"}"#,
    )
    .unwrap();
    assert!(matches!(future, ActivityEvent::Tool { tool_kind: Some(ToolKind::Other), .. }));
    assert_eq!(ToolKind::parse("teleport"), None, "parse stays strict");
}

/// The relay caps by UTF-16 code units, so the clamp must too: an astral
/// emoji weighs 2, and a cut never splits its surrogate pair.
#[test]
fn tool_preview_clamps_by_utf16_units() {
    let units = |text: &str| text.encode_utf16().count();
    // 199 ASCII + one emoji = 200 chars but 201 units: the emoji goes.
    let straddling = format!("{}\u{1F600}tail", "x".repeat(TOOL_PREVIEW_TEXT_MAX - 1));
    // 198 ASCII + one emoji = exactly 200 units: kept whole.
    let fitting = format!("{}\u{1F600}tail", "x".repeat(TOOL_PREVIEW_TEXT_MAX - 2));
    let mut entity = EntityRef::new("comment", straddling.clone());
    entity.identifier = Some(fitting.clone());
    entity.title = Some("\u{1F600}".repeat(TOOL_PREVIEW_TEXT_MAX));
    let clamped = ToolPreview {
        id: Some(straddling.clone()),
        identifier: Some(straddling.clone()),
        title: Some(fitting.clone()),
        url: Some(straddling.clone()),
        status: Some(straddling.clone()),
        refs: vec![entity],
        ..ToolPreview::default()
    }
    .clamp();
    let cut = "x".repeat(TOOL_PREVIEW_TEXT_MAX - 1);
    for field in [&clamped.id, &clamped.identifier, &clamped.url, &clamped.status] {
        assert_eq!(field.as_deref(), Some(cut.as_str()));
    }
    let kept = format!("{}\u{1F600}", "x".repeat(TOOL_PREVIEW_TEXT_MAX - 2));
    assert_eq!(clamped.title.as_deref(), Some(kept.as_str()));
    let entity = &clamped.refs[0];
    assert_eq!(entity.id, cut);
    assert_eq!(entity.identifier.as_deref(), Some(kept.as_str()));
    // All emoji: 100 of them = 200 units, never an odd half.
    let title = entity.title.as_deref().unwrap();
    assert_eq!(units(title), TOOL_PREVIEW_TEXT_MAX);
    assert_eq!(title.chars().count(), TOOL_PREVIEW_TEXT_MAX / 2);
    // Short strings pass untouched.
    assert_eq!(truncate_utf16("a\u{1F600}", 3), "a\u{1F600}");
    assert_eq!(truncate_utf16("a\u{1F600}", 2), "a");
    assert_eq!(truncate_utf16("", 0), "");
}

/// EXP-848: the turn slot's wire shape — `{kind, state, at?}` — and the
/// contract's `turnState` vocabulary, byte for byte.
#[test]
fn turn_serializes_to_the_relay_schema_and_matches_the_contract() {
    assert_eq!(
        ClientFrame::Activity {
            event: ActivityEvent::turn(TurnState::Started),
            seq: 0,
        }
        .to_json(),
        r#"{"t":"activity","event":{"kind":"turn","state":"started"},"seq":0}"#
    );
    let mut ended = ActivityEvent::turn(TurnState::Ended);
    *ended.at_mut() = Some(7);
    assert_eq!(
        ClientFrame::Activity { event: ended, seq: 0 }.to_json(),
        r#"{"t":"activity","event":{"kind":"turn","state":"ended","at":7},"seq":0}"#
    );
    // The viewer role reads them back (EXP-696); an unknown state does not
    // parse.
    assert_eq!(
        serde_json::from_str::<ActivityEvent>(r#"{"kind":"turn","state":"started"}"#).unwrap(),
        ActivityEvent::Turn {
            state: TurnState::Started,
            started_at: None,
            tokens: None,
            writing: None,
            at: None
        }
    );
    assert!(
        serde_json::from_str::<ActivityEvent>(r#"{"kind":"turn","state":"thinking"}"#).is_err()
    );
    // The contract owns the vocabulary, and `Ended` is the DEFAULT: a
    // client that has seen no turn event never pulses.
    assert_eq!(TurnState::default(), TurnState::Ended);
    assert!(TurnState::Started.is_working());
    assert!(!TurnState::Ended.is_working());
}

/// EXP-746: the maximal snapshot, byte-for-byte in the zod's field order
/// (`options[{id,label,category?,value?,values?[{id,label}]}]`,
/// `currentMode?`, `modes?`, `commands?`, `at?`). Reordering a field here
/// reorders the wire.
#[test]
fn config_state_serializes_to_the_relay_schema_and_parses_back() {
    let event = ActivityEvent::ConfigState {
        options: vec![ConfigOption {
            category: Some("model".into()),
            value: Some("opus".into()),
            values: Some(vec![
                ConfigValue::new("opus", "Opus"),
                ConfigValue::new("sonnet", "Sonnet"),
            ]),
            ..ConfigOption::new("model", "Model")
        }],
        current_mode: Some("plan".into()),
        modes: vec![
            ConfigMode {
                description: Some("Read-only until approved".into()),
                ..ConfigMode::new("plan", "Plan")
            },
            ConfigMode::new("default", "Default"),
        ]
        .into(),
        commands: vec![
            ConfigCommand {
                hint: Some("instructions".into()),
                ..ConfigCommand::new("compact", "Compact the context")
            },
            ConfigCommand::new("new", "Start a fresh context"),
        ]
        .into(),
        at: Some(9),
    };
    assert_eq!(
        ClientFrame::Activity { event: event.clone(), seq: 0 }.to_json(),
        r#"{"t":"activity","event":{"kind":"config_state","options":[{"id":"model","label":"Model","category":"model","value":"opus","values":[{"id":"opus","label":"Opus"},{"id":"sonnet","label":"Sonnet"}]}],"currentMode":"plan","modes":[{"id":"plan","label":"Plan","description":"Read-only until approved"},{"id":"default","label":"Default"}],"commands":[{"name":"compact","description":"Compact the context","hint":"instructions"},{"name":"new","description":"Start a fresh context"}],"at":9},"seq":0}"#
    );
    assert_eq!(
        ViewerFrame::parse(&ClientFrame::Activity { event: event.clone(), seq: 0 }.to_json()).unwrap(),
        ViewerFrame::Activity { event, seq: 0 }
    );
}

#[test]
fn config_state_omits_every_absent_optional() {
    // A read-only run with no modes and no agent commands is the whole
    // frame minus five keys — nothing may serialize as `null`.
    let event = ActivityEvent::ConfigState {
        options: Vec::new(),
        current_mode: None,
        modes: None,
        commands: None,
        at: None,
    };
    assert_eq!(
        serde_json::to_string(&event).unwrap(),
        r#"{"kind":"config_state","options":[]}"#
    );
    // An option with no category/value/values is equally bare.
    let bare = ActivityEvent::ConfigState {
        options: vec![ConfigOption::new("effort", "Effort")],
        current_mode: None,
        modes: None,
        commands: None,
        at: None,
    };
    assert_eq!(
        serde_json::to_string(&bare).unwrap(),
        r#"{"kind":"config_state","options":[{"id":"effort","label":"Effort"}]}"#
    );
}

/// EXP-877 — the wire's ONE surviving option, `model`, both ways: the
/// engine publishes a VALUE with no `values` (switching is a `/model
/// <alias>` message, not a menu pick), and a publisher that DOES describe
/// its values still parses into them. `values: None` is the wire's
/// "read-only on this run" and must not decay into an empty menu.
#[test]
fn config_state_carries_the_model_option_with_or_without_values() {
    let bare: ActivityEvent = serde_json::from_str(
        r#"{"kind":"config_state","options":[{"id":"model","label":"Model","category":"model","value":"opus"}]}"#,
    )
    .unwrap();
    let ActivityEvent::ConfigState { options, .. } = &bare else {
        panic!("a config_state: {bare:?}");
    };
    assert_eq!(
        options,
        &vec![ConfigOption {
            category: Some("model".to_string()),
            value: Some("opus".to_string()),
            ..ConfigOption::new("model", "Model")
        }]
    );
    assert!(options[0].values.is_none(), "no menu on the wire");

    let described: ActivityEvent = serde_json::from_str(
        r#"{"kind":"config_state","options":[{"id":"model","label":"Model","value":"sonnet","values":[{"id":"opus","label":"Opus"},{"id":"sonnet","label":"Sonnet"}]}]}"#,
    )
    .unwrap();
    let ActivityEvent::ConfigState { options, .. } = &described else {
        panic!("a config_state: {described:?}");
    };
    assert_eq!(options[0].value.as_deref(), Some("sonnet"));
    assert_eq!(
        options[0].values.as_deref(),
        Some(&[ConfigValue::new("opus", "Opus"), ConfigValue::new("sonnet", "Sonnet")][..])
    );
}

#[test]
fn config_state_parses_a_frame_that_omits_modes_and_commands() {
    // Proves the `#[serde(default)]` on every optional: an internally
    // tagged enum has no per-field fallback, so a publisher that sends a
    // model chip and nothing else would otherwise fail the parse and the
    // viewer would render no chips at all.
    let parsed: ActivityEvent = serde_json::from_str(
        r#"{"kind":"config_state","options":[{"id":"model","label":"Model","value":""}]}"#,
    )
    .unwrap();
    assert_eq!(
        parsed,
        ActivityEvent::ConfigState {
            options: vec![ConfigOption {
                value: Some(String::new()),
                ..ConfigOption::new("model", "Model")
            }],
            current_mode: None,
            modes: None,
            commands: None,
            at: None,
        }
    );
    // Unknown future fields inside a nested struct are ignored too.
    let forward: ActivityEvent = serde_json::from_str(
        r#"{"kind":"config_state","options":[{"id":"a","label":"b","hologram":true}],"modes":[]}"#,
    )
    .unwrap();
    assert!(matches!(
        forward,
        ActivityEvent::ConfigState { ref modes, .. } if modes.as_deref() == Some(&[][..])
    ));
}

#[test]
fn usage_serializes_to_the_relay_schema_and_parses_back() {
    let metered = ActivityEvent::Usage {
        context_used: 124_000,
        context_size: 200_000,
        cost_usd: Some(1.25),
        at: Some(5),
    };
    assert_eq!(
        ClientFrame::Activity { event: metered.clone(), seq: 0 }.to_json(),
        r#"{"t":"activity","event":{"kind":"usage","contextUsed":124000,"contextSize":200000,"costUsd":1.25,"at":5},"seq":0}"#
    );
    // A plan run reports no spend: the key is absent, never `null`.
    assert_eq!(
        serde_json::to_string(&ActivityEvent::usage(0, 200_000, None)).unwrap(),
        r#"{"kind":"usage","contextUsed":0,"contextSize":200000}"#
    );
    assert_eq!(
        ViewerFrame::parse(&ClientFrame::Activity { event: metered.clone(), seq: 0 }.to_json()).unwrap(),
        ViewerFrame::Activity { event: metered, seq: 0 }
    );
}

// EXP-785/786/784: the three wire additions, byte-exact against
// protocol.ts and parsed back through the viewer path.
#[test]
fn tool_carries_its_call_id_and_kind_under_tool_kind_never_kind() {
    let event = ActivityEvent::Tool {
        name: "Edit".into(),
        detail: Some("src/main.rs".into()),
        id: Some("tc-1".into()),
        tool_kind: Some(ToolKind::Edit),
        subagent_id: None,
        at: None,
    };
    let json = serde_json::to_string(&event).unwrap();
    assert_eq!(
        json,
        r#"{"kind":"tool","name":"Edit","detail":"src/main.rs","id":"tc-1","toolKind":"edit"}"#
    );
    assert_eq!(serde_json::from_str::<ActivityEvent>(&json).unwrap(), event);
    // A pre-EXP-785 frame still parses, with both absent.
    assert_eq!(
        serde_json::from_str::<ActivityEvent>(r#"{"kind":"tool","name":"Edit"}"#).unwrap(),
        ActivityEvent::tool("Edit", None)
    );
    assert_eq!(
        serde_json::to_string(&ToolKind::SwitchMode).unwrap(),
        r#""switch_mode""#
    );
}

#[test]
fn tool_kind_matches_the_contract() {
    for kind in ToolKind::ALL {
        assert_eq!(ToolKind::parse(kind.as_str()), Some(kind));
        assert_eq!(
            serde_json::to_string(&kind).unwrap(),
            format!("\"{}\"", kind.as_str())
        );
    }
    assert_eq!(ToolKind::parse("teleport"), None);
}

#[test]
fn tool_update_serializes_to_the_relay_schema_and_parses_back() {
    let settled = ActivityEvent::tool_update("tc-1", Some(ToolUpdateStatus::Failed), None);
    assert_eq!(
        serde_json::to_string(&settled).unwrap(),
        r#"{"kind":"tool_update","id":"tc-1","status":"failed"}"#
    );
    let diffed = ActivityEvent::tool_update(
        "tc-2",
        Some(ToolUpdateStatus::Completed),
        Some("--- a/x\n+++ b/x\n".into()),
    );
    let json = serde_json::to_string(&diffed).unwrap();
    assert_eq!(
        json,
        r#"{"kind":"tool_update","id":"tc-2","status":"completed","diff":"--- a/x\n+++ b/x\n"}"#
    );
    assert_eq!(serde_json::from_str::<ActivityEvent>(&json).unwrap(), diffed);
    // EXP-895: an `execute` call's output rides the SAME event, after the
    // diff slot and before `at` — the relay's zod order.
    let printed = ActivityEvent::ToolUpdate {
        id: "tc-4".into(),
        status: Some(ToolUpdateStatus::Completed),
        script: None,
        diff: None,
        output: Some("\\ 2 more lines truncated\nall tests passed\n".into()),
        at: None,
        preview: None,
    };
    let json = serde_json::to_string(&printed).unwrap();
    assert_eq!(
        json,
        r#"{"kind":"tool_update","id":"tc-4","status":"completed","output":"\\ 2 more lines truncated\nall tests passed\n"}"#
    );
    assert_eq!(serde_json::from_str::<ActivityEvent>(&json).unwrap(), printed);
    // A bare update (no status, no diff, no output) is legal and says
    // nothing; a pre-895 publisher sends no `output` key at all.
    assert_eq!(
        serde_json::from_str::<ActivityEvent>(r#"{"kind":"tool_update","id":"tc-3"}"#).unwrap(),
        ActivityEvent::tool_update("tc-3", None, None)
    );
}

#[test]
fn rate_limit_serializes_to_the_relay_schema_and_clears_on_empty_or_ok() {
    let limited = ActivityEvent::rate_limit(
        "rejected",
        Some(1_700_000_000_000),
        Some("5-hour limit reached".into()),
    );
    let json = serde_json::to_string(&limited).unwrap();
    assert_eq!(
        json,
        r#"{"kind":"rate_limit","status":"rejected","resetsAt":1700000000000,"message":"5-hour limit reached"}"#
    );
    assert_eq!(serde_json::from_str::<ActivityEvent>(&json).unwrap(), limited);
    assert_eq!(
        serde_json::to_string(&ActivityEvent::rate_limit("", None, None)).unwrap(),
        r#"{"kind":"rate_limit","status":""}"#
    );
    assert!(rate_limit_clears(""));
    assert!(rate_limit_clears("ok"));
    assert!(rate_limit_clears(" OK "));
    assert!(!rate_limit_clears("allowed_warning"));
    assert!(!rate_limit_clears("rejected"));
}

/// An API failure is a ROW: camelCase optionals, omitted when unset,
/// and never the rate-limit slot's shape.
#[test]
fn api_error_serializes_inline_and_camel_case() {
    let mut full = ActivityEvent::api_error(
        "API Error: No response from API (waited 3m, then 10m on the retry).",
        Some("server_error".into()),
    );
    if let ActivityEvent::ApiError { subagent_id, .. } = &mut full {
        *subagent_id = Some("toolu_1".into());
    }
    let json = serde_json::to_string(&full).unwrap();
    assert_eq!(
        json,
        r#"{"kind":"api_error","message":"API Error: No response from API (waited 3m, then 10m on the retry).","errorType":"server_error","subagentId":"toolu_1"}"#
    );
    assert_eq!(serde_json::from_str::<ActivityEvent>(&json).unwrap(), full);
    assert_eq!(
        serde_json::to_string(&ActivityEvent::api_error("API Error: Connection dropped", None))
            .unwrap(),
        r#"{"kind":"api_error","message":"API Error: Connection dropped"}"#
    );
    // The redactor sees the message.
    let mut event = ActivityEvent::api_error("secret", None);
    assert_eq!(event.text_fields_mut().len(), 1);
}

/// FEED-35: the wall rule — locked ×2 with web `rateLimitIsWall`.
#[test]
fn a_wall_is_a_rejection_or_a_notice_never_a_warning() {
    assert!(rate_limit_is_wall("rejected", None));
    assert!(rate_limit_is_wall(" rejected ", None));
    assert!(rate_limit_is_wall("allowed_warning", Some("You've hit your limit")));
    assert!(!rate_limit_is_wall("allowed_warning", None));
    assert!(!rate_limit_is_wall("allowed_warning", Some("   ")));
    assert!(!rate_limit_is_wall("", None));
    assert!(!rate_limit_is_wall("ok", None));
}

/// EXP-831: the clock rule — past the reset plus a minute the wall is
/// gone; inside it, and with no reset at all, it stands.
#[test]
fn a_wall_expires_a_minute_past_its_reset() {
    let now = 1_700_000_000_000;
    assert!(rate_limit_expired(Some(now - 61_000), now));
    assert!(!rate_limit_expired(Some(now - 60_000), now));
    assert!(!rate_limit_expired(Some(now - 1_000), now));
    assert!(!rate_limit_expired(Some(now + 3_600_000), now));
    assert!(!rate_limit_expired(None, now));
}

#[test]
fn text_fields_mut_skips_config_ids_values_and_command_names() {
    // EXP-511's reverse rewrite walks free text ONLY. Ids, the value in
    // force, the category and a command's name are machine fields: a
    // rewritten id would name nothing the engine can set.
    let mut event = ActivityEvent::ConfigState {
        options: vec![ConfigOption {
            category: Some("model".into()),
            value: Some("opus".into()),
            values: Some(vec![ConfigValue::new("opus", "Opus")]),
            ..ConfigOption::new("model", "Model")
        }],
        current_mode: Some("plan".into()),
        modes: Some(vec![ConfigMode {
            description: Some("Read-only".into()),
            ..ConfigMode::new("plan", "Plan")
        }]),
        commands: Some(vec![ConfigCommand::new("compact", "Compact the context")]),
        at: None,
    };
    let seen: Vec<String> = event
        .text_fields_mut()
        .into_iter()
        .map(|field| field.clone())
        .collect();
    assert_eq!(
        seen,
        vec![
            "Model".to_string(),
            "Opus".to_string(),
            "Plan".to_string(),
            "Read-only".to_string(),
            "Compact the context".to_string(),
        ]
    );
    // `usage` carries no free text at all.
    assert!(ActivityEvent::usage(1, 2, None).text_fields_mut().is_empty());
    // EXP-1051: neither does `context_layout` — a segment's `detail` is a
    // machine-derived file label, not something a rewrite may touch.
    assert!(ActivityEvent::context_layout(vec![ContextSegment {
        key: ContextSegmentKey::Project,
        tokens: 9800,
        source: ContextSegmentSource::Estimated,
        detail: Some("CLAUDE.md".to_string()),
    }])
    .text_fields_mut()
    .is_empty());
}

#[test]
fn activity_reset_is_a_bare_tag() {
    assert_eq!(ClientFrame::ActivityReset.to_json(), r#"{"t":"activity_reset"}"#);
}

#[test]
fn at_mut_reaches_every_kind() {
    let mut events = vec![
        ActivityEvent::narration("n"),
        ActivityEvent::tool("Edit", None),
        ActivityEvent::diff("d"),
        ActivityEvent::user_message("u"),
        ActivityEvent::Question {
            text: "q".into(),
            options: vec![QuestionOption::new("a", "1")],
            multi_select: None,
            plan_mode: None,
            id: "q1".into(),
            ask_id: None,
            index: None,
            total: None,
            header: None,
            at: None,
        },
        ActivityEvent::QuestionResolved {
            id: None,
            ask_id: None,
            answers: None,
            dismissed: None,
            at: None,
        },
        ActivityEvent::AnswerAck { id: "i".into(), ask_id: None, at: None },
        ActivityEvent::Subagent {
            id: "a".into(),
            agent_type: "t".into(),
            status: SubagentStatus::Started,
            detail: None,
            at: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
        },
        ActivityEvent::Permission { tool: "Bash".into(), detail: None, at: None },
        ActivityEvent::compaction(CompactionPhase::Started, None),
        ActivityEvent::api_error("API Error: Connection dropped", None),
        ActivityEvent::ConfigState {
            options: vec![ConfigOption::new("model", "Model")],
            current_mode: None,
            modes: None,
            commands: None,
            at: None,
        },
        ActivityEvent::usage(1, 2, None),
        ActivityEvent::context_layout(vec![ContextSegment {
            key: ContextSegmentKey::Base,
            tokens: 21_000,
            source: ContextSegmentSource::Measured,
            detail: None,
        }]),
        ActivityEvent::tool_update("t", None, None),
        ActivityEvent::rate_limit("rejected", None, None),
    ];
    for event in &mut events {
        *event.at_mut() = Some(7);
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains(r#""at":7"#), "{json}");
    }
}

#[test]
fn narration_anchor_serializes_camel_case_and_omits_none() {
    // EXP-483: the splice anchor rides the wire as `beforeQuestionId`
    // and stays entirely absent on ordinary narration.
    let plain = ActivityEvent::narration("hi");
    assert!(!serde_json::to_string(&plain).unwrap().contains("beforeQuestionId"));
    let anchored = ActivityEvent::Narration {
        text: "summary".into(),
        before_question_id: Some("toolu_01".into()),
        message_id: None,
        subagent_id: None,
        at: None,
    };
    assert!(serde_json::to_string(&anchored)
        .unwrap()
        .contains(r#""beforeQuestionId":"toolu_01""#));
}

#[test]
fn narration_identity_fields_serialize_camel_case_and_omit_none() {
    // EXP-772 / EXP-773: the merge key and the subagent scope ride the
    // wire as `messageId` / `subagentId`, absent on plain narration.
    let plain = serde_json::to_string(&ActivityEvent::narration("hi")).unwrap();
    assert!(!plain.contains("messageId"), "{plain}");
    assert!(!plain.contains("subagentId"), "{plain}");
    let scoped = ActivityEvent::Narration {
        text: "inside".into(),
        before_question_id: None,
        message_id: Some("msg_01".into()),
        subagent_id: Some("toolu_task".into()),
        at: None,
    };
    let json = serde_json::to_string(&scoped).unwrap();
    assert!(json.contains(r#""messageId":"msg_01""#), "{json}");
    assert!(json.contains(r#""subagentId":"toolu_task""#), "{json}");
    assert_eq!(serde_json::from_str::<ActivityEvent>(&json).unwrap(), scoped);
    let user = ActivityEvent::UserMessage {
        text: "go".into(),
        subagent_id: Some("toolu_task".into()),
        at: None,
    };
    let json = serde_json::to_string(&user).unwrap();
    assert!(json.contains(r#""subagentId":"toolu_task""#), "{json}");
    assert_eq!(serde_json::from_str::<ActivityEvent>(&json).unwrap(), user);
}

#[test]
fn answer_frame_deserializes_camel_case() {
    assert_eq!(
        ServerFrame::parse(
            r#"{"t":"answer","questionId":"toolu_01#0","askId":"toolu_01","keys":["1","3"]}"#
        )
        .unwrap(),
        ServerFrame::Answer {
            question_id: "toolu_01#0".into(),
            ask_id: Some("toolu_01".into()),
            keys: vec!["1".into(), "3".into()],
            text: None,
        }
    );
    // A plan answer carries no askId.
    assert_eq!(
        ServerFrame::parse(r#"{"t":"answer","questionId":"plan-1","keys":["1"]}"#).unwrap(),
        ServerFrame::Answer {
            question_id: "plan-1".into(),
            ask_id: None,
            keys: vec!["1".into()],
            text: None,
        }
    );
    // EXP-513: a free-text answer rides its typed reply.
    assert_eq!(
        ServerFrame::parse(
            r#"{"t":"answer","questionId":"toolu_01#0","askId":"toolu_01","keys":["4"],"text":"purple"}"#
        )
        .unwrap(),
        ServerFrame::Answer {
            question_id: "toolu_01#0".into(),
            ask_id: Some("toolu_01".into()),
            keys: vec!["4".into()],
            text: Some("purple".into()),
        }
    );
}

#[test]
fn question_options_omit_free_text_unless_set() {
    // Pre-EXP-513 consumers must see byte-identical frames for ordinary
    // options; a free-text row carries the flag.
    let plain = serde_json::to_string(&QuestionOption::new("Red", "1")).unwrap();
    assert_eq!(plain, r#"{"label":"Red","key":"1"}"#);
    let free = QuestionOption {
        free_text: true,
        ..QuestionOption::new("Type something.", "4")
    };
    assert_eq!(
        serde_json::to_string(&free).unwrap(),
        r#"{"label":"Type something.","key":"4","freeText":true}"#
    );
}

#[test]
fn client_frames_satisfy_relay_zod_constraints() {
    // Round-trip our own serialization through a permissive parse to
    // assert the tag names the relay's discriminated union expects.
    for (frame, tag) in [
        (
            ClientFrame::Online { device_id: "d" },
            "online",
        ),
        (ClientFrame::join(), "join"),
        (ClientFrame::Input { data: String::new() }, "input"),
        (ClientFrame::Kill, "kill"),
        (
            ClientFrame::SetConfig {
                id: "model".into(),
                value: "opus".into(),
            },
            "set_config",
        ),
        (ClientFrame::SetMode { id: "plan".into() }, "set_mode"),
        (ClientFrame::Bye { outcome: None }, "bye"),
        (ClientFrame::ActivityReset, "activity_reset"),
    ] {
        let value: serde_json::Value = serde_json::from_str(&frame.to_json()).unwrap();
        assert_eq!(value["t"], tag, "tag mismatch for {frame:?}");
    }
}

// ── ServerFrame vectors — captured relay strings (hub.ts `frame(...)`
// emits `JSON.stringify` of exactly these objects).

#[test]
fn check_in_and_history_frames_deserialize() {
    // The check-in nudge is a bare tag frame.
    assert_eq!(
        ServerFrame::parse(r#"{"t":"check_in"}"#).unwrap(),
        ServerFrame::CheckIn
    );
    // VAPP-43: the relay carries no history any more; a stray ask from
    // an old relay drops like any unknown frame.
    assert_eq!(ServerFrame::parse(r#"{"t":"history_request","sessionId":"sess-1"}"#), None);
    // NEW-55: the relay rings the voice device for a call.
    assert_eq!(
        ServerFrame::parse(r#"{"t":"call_ring","callId":"call-1","agentId":"agent-1"}"#)
            .unwrap(),
        ServerFrame::CallRing {
            call_id: "call-1".to_string(),
            agent_id: "agent-1".to_string(),
            mode: None,
            phrase: None,
        }
    );
    // EXP-1859: a turn call's ring carries its mode and the wake phrase.
    assert_eq!(
        ServerFrame::parse(r#"{"t":"call_ring","callId":"call-1","agentId":"agent-1","mode":"turn","phrase":"Hey Ops"}"#).unwrap(),
        ServerFrame::CallRing {
            call_id: "call-1".to_string(),
            agent_id: "agent-1".to_string(),
            mode: Some("turn".to_string()),
            phrase: Some("Hey Ops".to_string()),
        }
    );
    assert_eq!(ServerFrame::parse(r#"{"t":"call_ring","callId":"call-1"}"#), None);
    // EXP-783: a page ask (VAPP-43: from an eNet viewer, the session
    // filled in from the envelope).
    assert_eq!(
        ServerFrame::parse(
            r#"{"t":"history_page","sessionId":"sess-1","requestId":"h7","beforeSeq":40,"limit":20}"#
        )
        .unwrap(),
        ServerFrame::HistoryPage {
            session_id: "sess-1".to_string(),
            request_id: "h7".to_string(),
            before_seq: 40,
            limit: 20,
        }
    );
    // EXP-1292: the relay start path is gone (a start = a queued
    // `sessions` row the device picks up off Electric); a stray
    // `start_session` from an old relay drops like any unknown frame.
    assert_eq!(
        ServerFrame::parse(r#"{"t":"start_session","issueId":"issue-9"}"#),
        None
    );
    // Unknown future frames still drop silently, never kill the socket.
    assert_eq!(ServerFrame::parse(r#"{"t":"telepathy"}"#), None);
}

/// EXP-796: the chunk's wire form is unchanged for a publisher (no
/// `sessionId` key at all), and names the session from a control socket.
#[test]
fn history_chunk_serializes_session_id_only_when_set() {
    let chunk = ClientFrame::HistoryChunk {
        session_id: None,
        request_id: "h7".to_string(),
        events: vec![ActivityEvent::narration("older")],
        seqs: vec![39],
        done: true,
    };
    assert_eq!(
        chunk.to_json(),
        r#"{"t":"history_chunk","requestId":"h7","events":[{"kind":"narration","text":"older"}],"seqs":[39],"done":true}"#
    );
    let chunk = ClientFrame::HistoryChunk {
        session_id: Some("sess-1".to_string()),
        request_id: "h7".to_string(),
        events: Vec::new(),
        seqs: Vec::new(),
        done: true,
    };
    assert_eq!(
        chunk.to_json(),
        r#"{"t":"history_chunk","sessionId":"sess-1","requestId":"h7","events":[],"seqs":[],"done":true}"#
    );
}

#[test]
fn remaining_server_frames_deserialize() {
    assert_eq!(
        ServerFrame::parse(r#"{"t":"input","data":"ls\r"}"#).unwrap(),
        ServerFrame::Input { data: "ls\r".into() }
    );
    assert_eq!(ServerFrame::parse(r#"{"t":"kill"}"#).unwrap(), ServerFrame::Kill { session_id: None, reason: None });
    // VAPP-43: down the control socket the relay names the session.
    assert_eq!(
        ServerFrame::parse(r#"{"t":"kill","sessionId":"s1"}"#).unwrap(),
        ServerFrame::Kill { session_id: Some("s1".to_string()), reason: None }
    );
    assert_eq!(
        ServerFrame::parse(r#"{"t":"kill","sessionId":"s1","reason":"deleted"}"#).unwrap(),
        ServerFrame::Kill { session_id: Some("s1".to_string()), reason: Some("deleted".to_string()) }
    );
    assert_eq!(
        ServerFrame::parse(r#"{"t":"interrupt","sessionId":"s1"}"#).unwrap(),
        ServerFrame::Interrupt { session_id: Some("s1".to_string()) }
    );
    // EXP-790/EXP-861: the viewer's Stop and a queue revoke, relay →
    // publisher; the send side spells the same bytes every client does.
    assert_eq!(
        ServerFrame::parse(r#"{"t":"interrupt"}"#).unwrap(),
        ServerFrame::Interrupt { session_id: None }
    );
    assert_eq!(
        ServerFrame::parse(r#"{"t":"unqueue","id":"m1"}"#).unwrap(),
        ServerFrame::Unqueue {
            id: "m1".to_string()
        }
    );
    // EXP-988/EXP-936: the compaction request, relay → publisher; `keep`
    // is optional on the wire.
    assert_eq!(
        ServerFrame::parse(r#"{"t":"compact_request","sessionId":"s1","keep":"open threads"}"#)
            .unwrap(),
        ServerFrame::CompactRequest {
            session_id: "s1".to_string(),
            keep: Some("open threads".to_string()),
        }
    );
    assert_eq!(
        ServerFrame::parse(r#"{"t":"compact_request","sessionId":"s1"}"#).unwrap(),
        ServerFrame::CompactRequest {
            session_id: "s1".to_string(),
            keep: None,
        }
    );
    // EXP-936: the verdict, publisher → relay; `refusedBecause` rides only
    // on a refusal.
    assert_eq!(
        CompactVerdict::Accepted.frame("s1").to_json(),
        r#"{"t":"compact_verdict","sessionId":"s1","accepted":true}"#
    );
    assert_eq!(
        CompactVerdict::Refused(CompactRefusal::TooEarly)
            .frame("s1")
            .to_json(),
        r#"{"t":"compact_verdict","sessionId":"s1","accepted":false,"refusedBecause":"too_early"}"#
    );
    assert_eq!(
        CompactVerdict::Refused(CompactRefusal::Cooldown)
            .frame("s1")
            .to_json(),
        r#"{"t":"compact_verdict","sessionId":"s1","accepted":false,"refusedBecause":"cooldown"}"#
    );
    for reason in [
        CompactRefusal::TooEarly,
        CompactRefusal::Cooldown,
        CompactRefusal::NotOwnSession,
        CompactRefusal::UnsupportedAgent,
    ] {
        assert_eq!(serde_json::to_string(&reason).unwrap(), format!("\"{}\"", reason.code()));
    }
    assert_eq!(ClientFrame::Interrupt.to_json(), r#"{"t":"interrupt"}"#);
    assert_eq!(
        ClientFrame::Unqueue {
            id: "m1".to_string()
        }
        .to_json(),
        r#"{"t":"unqueue","id":"m1"}"#
    );
    // The queue slot round-trips with the relay's field names.
    let queue = ActivityEvent::queue(vec![
        QueuedMessage {
            id: "m1".to_string(),
            text: "first".to_string(),
            sent: false,
        },
        QueuedMessage {
            id: "m2".to_string(),
            text: "second".to_string(),
            sent: true,
        },
    ]);
    let json = serde_json::to_value(&queue).unwrap();
    assert_eq!(json["kind"], "queue");
    assert_eq!(json["messages"][0]["id"], "m1");
    assert_eq!(json["messages"][0]["text"], "first");
    // EXP-873: `sent` rides the wire only when true — a held line stays
    // byte-identical to the EXP-861 shape, and an absent flag reads held.
    assert!(json["messages"][0].get("sent").is_none());
    assert_eq!(json["messages"][1]["sent"], true);
    assert_eq!(serde_json::from_value::<ActivityEvent>(json).unwrap(), queue);
    // EXP-746: the relay forwards a viewer's chip change verbatim; the
    // BLANK value ("CLI default") is a legitimate payload, not a
    // malformed one.
    assert_eq!(
        ServerFrame::parse(r#"{"t":"set_config","id":"model","value":"opus"}"#).unwrap(),
        ServerFrame::SetConfig {
            id: "model".into(),
            value: "opus".into(),
        }
    );
    assert_eq!(
        ServerFrame::parse(r#"{"t":"set_config","id":"model","value":""}"#).unwrap(),
        ServerFrame::SetConfig {
            id: "model".into(),
            value: String::new(),
        }
    );
    assert_eq!(
        ServerFrame::parse(r#"{"t":"set_mode","id":"plan"}"#).unwrap(),
        ServerFrame::SetMode { id: "plan".into() }
    );
    assert_eq!(
        ServerFrame::parse(r#"{"t":"bye","outcome":"publisher_lost"}"#).unwrap(),
        ServerFrame::Bye {
            outcome: Some("publisher_lost".into())
        }
    );
    assert_eq!(
        ServerFrame::parse(r#"{"t":"bye"}"#).unwrap(),
        ServerFrame::Bye { outcome: None }
    );
    assert_eq!(
        ServerFrame::parse(r#"{"t":"error","code":"no_such_session"}"#).unwrap(),
        ServerFrame::Error {
            code: "no_such_session".into(),
            message: None,
        }
    );
}

#[test]
fn unknown_or_malformed_frames_parse_to_none() {
    // Mirror of the relay's silent-drop: never kill the socket on a
    // future frame type or junk.
    assert_eq!(ServerFrame::parse(r#"{"t":"future_frame"}"#), None);
    assert_eq!(ServerFrame::parse("not json"), None);
    assert_eq!(ServerFrame::parse(r#"{"cols":1}"#), None);
    // The retired PTY-mirror frames take the same path as any unknown
    // frame — an old relay's `resize`/`resync` must not kill the socket.
    assert_eq!(ServerFrame::parse(r#"{"t":"resize","cols":120,"rows":40}"#), None);
    assert_eq!(ServerFrame::parse(r#"{"t":"resync"}"#), None);
}

// ── EXP-696 viewer role: the send-side answer + the inbound vocabulary ──

#[test]
fn client_answer_serializes_camel_case_and_omits_none() {
    // Byte-for-byte the shape `answerFrame` validates and the shape the
    // web viewer sends (`JSON.stringify({t:"answer",questionId,askId,
    // keys,text})`, minus the keys it leaves undefined).
    assert_eq!(
        ClientFrame::Answer {
            question_id: "toolu_01#0".into(),
            ask_id: Some("toolu_01".into()),
            keys: vec!["1".into(), "3".into()],
            text: None,
        }
        .to_json(),
        r#"{"t":"answer","questionId":"toolu_01#0","askId":"toolu_01","keys":["1","3"]}"#
    );
    // A plan-approval answer has no ask to belong to.
    assert_eq!(
        ClientFrame::Answer {
            question_id: "plan-1".into(),
            ask_id: None,
            keys: vec!["1".into()],
            text: None,
        }
        .to_json(),
        r#"{"t":"answer","questionId":"plan-1","keys":["1"]}"#
    );
    // EXP-513: the typed reply for a freeText row rides `text`.
    assert_eq!(
        ClientFrame::Answer {
            question_id: "toolu_01#0".into(),
            ask_id: Some("toolu_01".into()),
            keys: vec!["4".into()],
            text: Some("purple".into()),
        }
        .to_json(),
        r#"{"t":"answer","questionId":"toolu_01#0","askId":"toolu_01","keys":["4"],"text":"purple"}"#
    );
}

#[test]
fn client_answer_round_trips_through_the_publisher_side_frame() {
    // The two halves of the same wire frame: what a viewer sends must be
    // exactly what a publisher parses (they are separate enums because
    // the DIRECTIONS differ, not the bytes).
    let sent = ClientFrame::Answer {
        question_id: "toolu_01#1".into(),
        ask_id: Some("toolu_01".into()),
        keys: vec!["2".into()],
        text: Some("purple".into()),
    }
    .to_json();
    assert_eq!(
        ServerFrame::parse(&sent).unwrap(),
        ServerFrame::Answer {
            question_id: "toolu_01#1".into(),
            ask_id: Some("toolu_01".into()),
            keys: vec!["2".into()],
            text: Some("purple".into()),
        }
    );
}

#[test]
fn client_set_config_and_set_mode_serialize() {
    // EXP-746: byte-for-byte the shapes `setConfigFrame`/`setModeFrame`
    // validate. Single-word fields — no camelCase rename anywhere.
    assert_eq!(
        ClientFrame::SetConfig {
            id: "model".into(),
            value: "opus".into(),
        }
        .to_json(),
        r#"{"t":"set_config","id":"model","value":"opus"}"#
    );
    // A BLANK value is the "CLI default / omit the flag" choice and must
    // stay ON the wire — the relay's zod deliberately has no `min(1)`
    // there, and dropping the key would parse as a malformed frame.
    assert_eq!(
        ClientFrame::SetConfig {
            id: "model".into(),
            value: String::new(),
        }
        .to_json(),
        r#"{"t":"set_config","id":"model","value":""}"#
    );
    assert_eq!(
        ClientFrame::SetMode { id: "plan".into() }.to_json(),
        r#"{"t":"set_mode","id":"plan"}"#
    );
    // Both halves of the same frame: what a viewer sends is exactly what
    // the publisher parses back off the relay.
    assert_eq!(
        ServerFrame::parse(
            &ClientFrame::SetConfig {
                id: "effort".into(),
                value: "high".into(),
            }
            .to_json()
        )
        .unwrap(),
        ServerFrame::SetConfig {
            id: "effort".into(),
            value: "high".into(),
        }
    );
}

#[test]
fn viewer_frames_deserialize_the_relay_vocabulary() {
    // Captured relay strings (hub.ts fans `frame(...)` = JSON.stringify of
    // exactly these objects to the activity audience).
    assert_eq!(
        ViewerFrame::parse(
            r#"{"t":"activity","event":{"kind":"narration","text":"Reading the file"},"seq":0}"#
        )
        .unwrap(),
        ViewerFrame::Activity {
            event: ActivityEvent::narration("Reading the file"),
            seq: 0,
        }
    );
    assert_eq!(
        ViewerFrame::parse(r#"{"t":"activity_reset"}"#).unwrap(),
        ViewerFrame::ActivityReset
    );
    // EXP-783: the marker NAMES its span — the relay emits `firstSeq`
    // and `lastSeq` on every one, so a spanless marker is not a frame
    // this build knows (it is ignored, and the quiet timer commits).
    assert_eq!(ViewerFrame::parse(r#"{"t":"activity_synced"}"#), None);
    assert_eq!(
        ViewerFrame::parse(
            r#"{"t":"activity_synced","firstSeq":12,"lastSeq":40,"truncated":true}"#
        )
        .unwrap(),
        ViewerFrame::ActivitySynced {
            first_seq: 12,
            last_seq: 40,
            truncated: Some(true),
        }
    );
    // EXP-648: `truncated` stays optional — absent means "not truncated".
    assert_eq!(
        ViewerFrame::parse(r#"{"t":"activity_synced","firstSeq":0,"lastSeq":4}"#).unwrap(),
        ViewerFrame::ActivitySynced {
            first_seq: 0,
            last_seq: 4,
            truncated: None,
        }
    );
    assert_eq!(
        ViewerFrame::parse(r#"{"t":"keepalive"}"#).unwrap(),
        ViewerFrame::Keepalive
    );
    assert_eq!(
        ViewerFrame::parse(r#"{"t":"bye","outcome":"publisher_lost"}"#).unwrap(),
        ViewerFrame::Bye {
            outcome: Some("publisher_lost".into()),
        }
    );
    assert_eq!(
        ViewerFrame::parse(r#"{"t":"bye"}"#).unwrap(),
        ViewerFrame::Bye { outcome: None }
    );
    assert_eq!(
        ViewerFrame::parse(r#"{"t":"error","code":"no_such_session"}"#).unwrap(),
        ViewerFrame::Error {
            code: "no_such_session".into(),
            message: None,
        }
    );
}

#[test]
fn viewer_ignores_publisher_bound_and_unknown_frames() {
    // The control/publisher inbound frames are not this role's business —
    // and, like any future frame, they must parse to None rather than
    // erroring the pump.
    assert_eq!(ViewerFrame::parse(r#"{"t":"check_in"}"#), None);
    assert_eq!(ViewerFrame::parse(r#"{"t":"input","data":"x"}"#), None);
    assert_eq!(ViewerFrame::parse(r#"{"t":"kill"}"#), None);
    assert_eq!(ViewerFrame::parse(r#"{"t":"telepathy"}"#), None);
    assert_eq!(ViewerFrame::parse("not json"), None);
    // An event kind from a newer desktop: dropped, socket untouched.
    assert_eq!(
        ViewerFrame::parse(r#"{"t":"activity","event":{"kind":"hologram"},"seq":0}"#),
        None
    );
}

#[test]
fn history_chunk_skips_unknown_event_kinds_per_event() {
    // Compat review R6 #3: a page holding one event from a newer device
    // used to fail as a whole — `done` never landed and the viewer's
    // in-flight ask stayed set, leaving "load earlier" dead until the
    // socket reconnected. Now the unknown slot is `None`, the known
    // event and the paging fields still land, and `seqs` stays aligned.
    assert_eq!(
        ViewerFrame::parse(
            r#"{"t":"history_chunk","requestId":"p3","events":[{"kind":"narration","text":"older"},{"kind":"from_the_future","payload":{"x":1}}],"seqs":[7,8],"done":true}"#
        )
        .unwrap(),
        ViewerFrame::HistoryChunk {
            request_id: "p3".to_string(),
            events: vec![Some(ActivityEvent::narration("older")), None],
            seqs: vec![7, 8],
            done: true,
        }
    );
    // A malformed element (not even an object) is skipped the same way.
    let ViewerFrame::HistoryChunk { events, done, .. } = ViewerFrame::parse(
        r#"{"t":"history_chunk","requestId":"p4","events":[42,{"kind":"narration","text":"kept"}],"seqs":[1,2],"done":false}"#,
    )
    .unwrap() else {
        panic!("expected a history chunk");
    };
    assert_eq!(events, vec![None, Some(ActivityEvent::narration("kept"))]);
    assert!(!done);
    // The array itself is still required: a page without one stays
    // non-conforming.
    assert_eq!(
        ViewerFrame::parse(r#"{"t":"history_chunk","requestId":"p5","done":true}"#),
        None
    );
}

#[test]
fn activity_events_round_trip_through_the_wire() {
    // The publisher serializes, the viewer deserializes: every kind must
    // survive the round trip with every optional field intact.
    let events = vec![
        ActivityEvent::Narration {
            text: "summary".into(),
            before_question_id: Some("toolu_01".into()),
            message_id: Some("msg_01".into()),
            subagent_id: Some("toolu_task".into()),
            at: Some(1_751_500_000_000),
        },
        ActivityEvent::narration("plain prose"),
        ActivityEvent::Tool {
            name: "Grep".into(),
            detail: Some("fn main".into()),
            id: None,
            tool_kind: None,
            subagent_id: Some("agent_01".into()),
            at: None,
        },
        ActivityEvent::tool("TodoWrite", None),
        ActivityEvent::diff("--- a\n+++ b\n"),
        ActivityEvent::user_message("fix the login bug"),
        ActivityEvent::Question {
            text: "Which color?".into(),
            options: vec![
                QuestionOption {
                    label: "Red".into(),
                    key: "1".into(),
                    description: Some("warm".into()),
                    free_text: false,
                },
                QuestionOption {
                    free_text: true,
                    ..QuestionOption::new("Type something.", "4")
                },
            ],
            multi_select: Some(true),
            plan_mode: Some(true),
            id: "toolu_01#1".into(),
            ask_id: Some("toolu_01".into()),
            index: Some(2),
            total: Some(3),
            header: Some("Color".into()),
            at: Some(7),
        },
        ActivityEvent::QuestionResolved {
            id: Some("toolu_01#0".into()),
            ask_id: Some("toolu_01".into()),
            answers: Some(vec!["Red".into()]),
            dismissed: Some(true),
            at: None,
        },
        ActivityEvent::AnswerAck {
            id: "toolu_01#0".into(),
            ask_id: None,
            at: None,
        },
        ActivityEvent::Subagent {
            id: "agent_01".into(),
            agent_type: "explore".into(),
            status: SubagentStatus::Completed,
            detail: Some("Map the steer crate".into()),
            at: None,
            tool_calls: None,
            title: None,
            workflow_id: None,
        },
        ActivityEvent::Permission {
            tool: "Bash".into(),
            detail: None,
            at: None,
        },
        ActivityEvent::ConfigState {
            options: vec![
                ConfigOption {
                    category: Some("model".into()),
                    value: Some("opus".into()),
                    values: Some(vec![ConfigValue::new("opus", "Opus")]),
                    ..ConfigOption::new("model", "Model")
                },
                ConfigOption::new("effort", "Effort"),
            ],
            current_mode: Some("plan".into()),
            modes: Some(vec![ConfigMode {
                description: Some("Read-only until approved".into()),
                ..ConfigMode::new("plan", "Plan")
            }]),
            commands: Some(vec![ConfigCommand::new("compact", "Compact the context")]),
            at: Some(11),
        },
        ActivityEvent::Usage {
            context_used: 124_000,
            context_size: 200_000,
            cost_usd: Some(1.25),
            at: None,
        },
        ActivityEvent::usage(0, 0, None),
    ];
    for event in events {
        let frame = ClientFrame::Activity {
            event: event.clone(),
            seq: 0,
        }
        .to_json();
        assert_eq!(
            ViewerFrame::parse(&frame).unwrap(),
            ViewerFrame::Activity { event: event.clone(), seq: 0 },
            "round trip {event:?}"
        );
    }
}

#[test]
fn question_option_defaults_fill_in_for_absent_fields() {
    // Pre-EXP-513 publishers omit `freeText` and options often carry no
    // description — both must parse, not fail (an internally-tagged enum
    // has no per-field fallback without `#[serde(default)]`).
    let parsed: QuestionOption =
        serde_json::from_str(r#"{"label":"Red","key":"1"}"#).unwrap();
    assert_eq!(parsed, QuestionOption::new("Red", "1"));
    assert!(!parsed.free_text);
    let free: QuestionOption =
        serde_json::from_str(r#"{"label":"Type something.","key":"4","freeText":true}"#)
            .unwrap();
    assert!(free.free_text);
    // Unknown future fields are ignored, never a parse failure.
    let forward: QuestionOption =
        serde_json::from_str(r#"{"label":"Red","key":"1","hologram":true}"#).unwrap();
    assert_eq!(forward.label, "Red");
}
