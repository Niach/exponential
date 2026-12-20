//! #EDE-360: the work between a chat's messages, for eDE's shell chat
//! (`apps/ede/ui/chat.express`): the root session's live transcript (its
//! journal on this machine, else the chat store; the same read as the
//! sidebar's traces, #EDE-239/#EDE-266) through THE viewer reducer
//! ([`steer::SteerFeed`]) into blocks the document draws in its `host` rows'
//! Embeds, catalogue components only (#EDE-358's gap list):
//!
//! * a run of tool calls = a `Trace`: one `TraceItem` per call (the IDE's
//!   Trace line, `steer::trace`), a run of several under its group caption
//!   (`tool_group_summary`); a settled call that printed or edited opens on
//!   its output as a `CodeBlock`, its diff as one genUI `Diff` per file
//!   (#EDE-363, `crate::ede_diff`; a diff no file reads from stays a
//!   `CodeBlock`);
//! * a workflow = THE Work card (`steer::work_card`): a `Card` with the
//!   header (`Icon`, name, the muted kind · progress · elapsed, a `Spinner`
//!   while it runs), the segment bar (`Box`es) and its rows as a `Trace`.
//!
//! Each block carries the `at` (epoch ms) of its first call; the chat
//! places it before the first message newer than that.

use serde_json::{json, Value};
use steer::frames::{ActivityEvent, SubagentStatus};
use steer::work_card::{WorkCard, WorkCardInput, WorkCardRow, WorkState};
use steer::{FeedItem, FeedKind, SteerFeed};

/// The newest events read for a chat's work.
pub(crate) const WORK_READ: usize = 600;
/// The lines a call's output or diff shows before it scrolls.
const OUTPUT_LINES: u32 = 12;
const DIFF_LINES: u32 = 16;

/// One block of work between two messages.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Block {
    /// The document's row id (`work:<first call>`).
    pub(crate) key: String,
    /// The first call's time (epoch ms), when the publisher stamped it.
    pub(crate) at: Option<i64>,
    /// The genUI surface the row's Embed draws (`{version, root, data}`).
    pub(crate) surface: Value,
}

/// The events of `session` on `device`, off the main thread: this
/// machine's own journal (live), else the chat store's newest.
pub(crate) fn read(store: &chat_store::sqlite::SqliteStore, data_dir: Option<&std::path::Path>, session: &str, device: &str) -> Vec<ActivityEvent> {
    let journal = data_dir.and_then(|dir| steer::history::read_journal(dir, session)).filter(|events| !events.is_empty());
    match journal {
        Some(events) => {
            let skip = events.len().saturating_sub(WORK_READ);
            events.into_iter().skip(skip).collect()
        }
        None => {
            let Ok(mut stored) = store.read_events(session, device, None, Some(WORK_READ)) else { return Vec::new() };
            stored.sort_by_key(|event| event.seq);
            stored.into_iter().filter_map(|event| serde_json::from_value(event.event).ok()).collect()
        }
    }
}

/// A line of a run: its Trace line and what it opens on.
struct Line {
    title: String,
    icon: String,
    status: &'static str,
    /// A `CodeBlock`'s `(code, language, failed)`.
    body: Option<(String, &'static str, bool)>,
    /// The call's file (an edit's detail): a hunks-only diff's path.
    path: Option<String>,
    /// The call's kind and detail for the group caption (`None` = not a call).
    call: Option<(&'static str, Option<String>, bool)>,
}

/// The blocks of `events` (`working` = the session still works: an open
/// call runs, else it settled with its session), oldest first.
pub(crate) fn blocks(events: &[ActivityEvent], working: bool, now_ms: i64) -> Vec<Block> {
    let mut feed = SteerFeed::new();
    for event in events {
        feed.apply(event.clone());
    }
    let workflow_ids: Vec<&str> = feed.workflows().iter().map(|workflow| workflow.id.as_str()).collect();
    let mut out = Vec::new();
    let mut run: Vec<Line> = Vec::new();
    let mut run_key: Option<String> = None;
    let mut run_at: Option<i64> = None;
    let close = |run: &mut Vec<Line>, key: &mut Option<String>, at: &mut Option<i64>, out: &mut Vec<Block>| {
        if let (false, Some(key)) = (run.is_empty(), key.take()) {
            out.push(Block { key: format!("work:{key}"), at: at.take(), surface: trace_surface(std::mem::take(run)) });
        }
        run.clear();
        *at = None;
    };
    for (index, item) in feed.items().iter().enumerate() {
        if item.subagent_id().is_some() {
            continue;
        }
        match &item.kind {
            FeedKind::Tool { started_at, settled_at, .. } if item.is_workflow_call(&workflow_ids) => {
                close(&mut run, &mut run_key, &mut run_at, &mut out);
                let Some(workflow) = item.call_id().and_then(|id| feed.workflow_for(id)) else { continue };
                let running = workflow.status == steer::WorkflowStatus::Running && working;
                let elapsed = started_at.map(|start| {
                    let end = if running { now_ms } else { settled_at.unwrap_or(now_ms) };
                    end.saturating_sub(start).max(0) as u64
                });
                let card = steer::work_card::work_card(&WorkCardInput::from_workflow(workflow, elapsed));
                out.push(Block { key: format!("work:{}", workflow.id), at: *started_at, surface: work_surface(&card) });
            }
            FeedKind::Tool { started_at, .. } => {
                if run_key.is_none() {
                    run_key = Some(item.call_id().map(str::to_string).unwrap_or_else(|| format!("i{index}")));
                }
                run_at = run_at.or(*started_at);
                run.push(tool_line(item, working));
            }
            FeedKind::Thought { running, duration_ms, .. } => {
                let model = steer::trace::trace_reasoning(*running && working, *duration_ms);
                run_key.get_or_insert_with(|| format!("i{index}"));
                run.push(Line { title: model.title, icon: model.icon, status: if *running && working { "running" } else { "done" }, body: None, path: None, call: None });
            }
            FeedKind::Subagent { workflow_id: None, status, title, agent_type, .. } => {
                let running = *status == SubagentStatus::Started && working;
                let label = title.as_deref().filter(|title| !title.trim().is_empty()).unwrap_or(agent_type);
                let model = steer::trace::trace_subagent(label, running, false, None);
                run_key.get_or_insert_with(|| format!("i{index}"));
                run.push(Line { title: model.title, icon: model.icon, status: if running { "running" } else { "done" }, body: None, path: None, call: None });
            }
            FeedKind::Narration { .. } | FeedKind::UserMessage { .. } | FeedKind::Question(_) | FeedKind::ApiError { .. } | FeedKind::Compaction => {
                close(&mut run, &mut run_key, &mut run_at, &mut out);
            }
            _ => {}
        }
    }
    close(&mut run, &mut run_key, &mut run_at, &mut out);
    out
}

/// One call's Trace line (the sidebar's [`crate::ede_sessions::trace_lines`]
/// wording) and its output or diff.
fn tool_line(item: &FeedItem, working: bool) -> Line {
    let FeedKind::Tool { name, detail, tool_kind, settled, failed, output, diff, .. } = &item.kind else {
        unreachable!("a tool row")
    };
    let kind = tool_kind.map(|kind| kind.as_str()).unwrap_or("other");
    let settled = *settled || !working;
    let (title, icon) = match steer::exp_tool_display(name, settled) {
        Some(display) => (display.caption.to_string(), steer::trace::icons::TOOL.to_string()),
        None => {
            let model = steer::trace::trace_tool(kind, name, detail.as_deref(), settled, *failed);
            (model.title, model.icon)
        }
    };
    let status = if *failed {
        "error"
    } else if settled {
        "done"
    } else {
        "running"
    };
    let present = |text: &Option<String>| text.as_deref().map(str::trim_end).filter(|text| !text.trim().is_empty()).map(str::to_string);
    let body = match (present(output), present(diff)) {
        (Some(output), _) if settled => Some((output, "ansi", *failed)),
        (_, Some(diff)) if settled => Some((diff, "diff", false)),
        _ => None,
    };
    Line { title, icon, status, body, path: detail.clone(), call: Some((kind, detail.clone(), *failed)) }
}

fn trace_item(id: String, line: Line) -> Value {
    let mut props = json!({"title": line.title, "icon": line.icon, "status": line.status, "size": "sm"});
    let mut node = json!({"id": id, "component": "TraceItem"});
    if let Some((code, language, failed)) = line.body {
        props["collapsible"] = json!(true);
        let diffs = if language == "diff" { crate::ede_diff::nodes(&format!("{id}_diff"), &code, line.path.as_deref(), Some(DIFF_LINES)) } else { Vec::new() };
        if !diffs.is_empty() {
            node["children"] = Value::Array(diffs);
            node["props"] = props;
            return node;
        }
        let mut code_props = json!({"code": code, "language": language, "size": "sm", "header": false, "copyable": true, "maxLines": if language == "diff" { DIFF_LINES } else { OUTPUT_LINES }});
        if failed {
            code_props["variant"] = json!("destructive");
        }
        node["children"] = json!([{"id": format!("{id}_code"), "component": "CodeBlock", "props": code_props}]);
    }
    node["props"] = props;
    node
}

/// A run as its `Trace`: one line, or several under the group caption.
fn trace_surface(lines: Vec<Line>) -> Value {
    let calls: Vec<(&'static str, Option<String>, bool)> = lines.iter().filter_map(|line| line.call.clone()).collect();
    let status = if lines.iter().any(|line| line.status == "running") {
        "running"
    } else if lines.iter().any(|line| line.status == "error") {
        "error"
    } else {
        "done"
    };
    let children: Vec<Value> = if calls.len() > 1 {
        let summary = steer::tool_group_summary::tool_group_summary(
            &calls.iter().map(|(kind, detail, failed)| steer::tool_group_summary::ToolCallSummary { kind, detail: detail.as_deref(), failed: *failed }).collect::<Vec<_>>(),
        );
        let items: Vec<Value> = lines.into_iter().enumerate().map(|(n, line)| trace_item(format!("line_{n}"), line)).collect();
        vec![json!({"id": "group", "component": "TraceItem", "props": {"title": summary, "icon": steer::trace::icons::TOOL, "status": status, "size": "sm", "collapsible": true}, "children": items})]
    } else {
        lines.into_iter().enumerate().map(|(n, line)| trace_item(format!("line_{n}"), line)).collect()
    };
    surface(json!({"id": "root", "component": "Trace", "props": {"size": "sm"}, "children": children}))
}

/// The segment bar's fill per state.
fn segment_color(state: WorkState) -> &'static str {
    match state {
        WorkState::Done => "$color.success",
        WorkState::Running => "$color.primary",
        WorkState::Failed => "$color.destructive",
        WorkState::Pending => "$color.muted",
    }
}

fn state_icon(state: WorkState) -> (&'static str, &'static str) {
    match state {
        WorkState::Done => ("trace-task-done", "done"),
        WorkState::Running => ("trace-task-running", "running"),
        WorkState::Failed => ("trace-failed", "error"),
        WorkState::Pending => ("trace-task-pending", "pending"),
    }
}

/// THE Work card as catalogue components: `Card` › header `Row` (+
/// `Spinner`), the segment bar, its rows (a phase's lanes as `TraceItem`s).
fn work_surface(card: &WorkCard) -> Value {
    use steer::work_card::geometry;
    let meta: Vec<&str> = [card.kind_word.as_deref(), card.progress.as_deref(), card.elapsed.as_deref()].into_iter().flatten().filter(|text| !text.is_empty()).collect();
    let meta = meta.join(steer::work_card::WORK_CARD_SEPARATOR);
    let mut header = vec![
        json!({"id": "head_icon", "component": "Icon", "props": {"name": card.icon, "size": "sm"}}),
        json!({"id": "head_name", "component": "Text", "props": {"text": card.name, "variant": "label", "truncate": "end"}}),
        json!({"id": "head_meta", "component": "Text", "props": {"text": meta, "variant": "muted", "truncate": "end"}, "style": {"flexGrow": 1, "minWidth": 0}}),
    ];
    if card.running {
        header.push(json!({"id": "head_spinner", "component": "Spinner", "props": {"size": "xs"}}));
    }
    let mut children = vec![json!({"id": "head", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": 8, "height": geometry::ROW}, "children": header})];
    if !card.segments.is_empty() {
        let segments: Vec<Value> = card
            .segments
            .iter()
            .enumerate()
            .map(|(n, segment)| {
                let fill = (segment.fill.clamp(0.0, 1.0) * 100.0).round();
                json!({"id": format!("seg_{n}"), "component": "Box", "style": {"flexGrow": 1, "flexBasis": 0, "height": geometry::SEGMENT_HEIGHT, "borderRadius": 2, "backgroundColor": "$color.muted", "overflow": "hidden"}, "children": [
                    {"id": format!("seg_{n}_fill"), "component": "Box", "style": {"width": format!("{fill}%"), "height": geometry::SEGMENT_HEIGHT, "backgroundColor": segment_color(segment.state)}}
                ]})
            })
            .collect();
        children.push(json!({"id": "segments", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "gap": geometry::SEGMENT_GAP, "marginBottom": 6}, "children": segments}));
    }
    let mut rows = Vec::new();
    for (n, row) in card.rows.iter().enumerate() {
        let id = format!("row_{n}");
        rows.push(match row {
            WorkCardRow::Folded { label, lanes, duration } => {
                let description = [Some(lanes.as_str()), duration.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(steer::work_card::WORK_CARD_SEPARATOR);
                json!({"id": id, "component": "TraceItem", "props": {"title": label, "icon": "trace-task-done", "description": description, "status": "done", "size": "sm"}})
            }
            WorkCardRow::Phase { title, state, detail, duration, lanes, more } => {
                let (icon, status) = state_icon(*state);
                let mut items: Vec<Value> = lanes
                    .iter()
                    .enumerate()
                    .map(|(l, lane)| {
                        let status = match lane.state.as_str() {
                            "running" => "running",
                            "error" => "error",
                            "queued" => "pending",
                            _ => "done",
                        };
                        let description = [lane.model.as_deref(), lane.duration.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(steer::work_card::WORK_CARD_SEPARATOR);
                        json!({"id": format!("{id}_lane_{l}"), "component": "TraceItem", "props": {"title": lane.label, "icon": steer::trace::icons::SUBAGENT, "description": description, "status": status, "size": "sm"}})
                    })
                    .collect();
                if let Some(more) = more {
                    items.push(json!({"id": format!("{id}_more"), "component": "Text", "props": {"text": more, "variant": "muted"}, "style": {"paddingLeft": geometry::LANE_INDENT}}));
                }
                let description = [detail.as_deref(), duration.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(steer::work_card::WORK_CARD_SEPARATOR);
                let mut node = json!({"id": id, "component": "TraceItem", "props": {"title": title, "icon": icon, "description": description, "status": status, "size": "sm"}});
                if !items.is_empty() {
                    node["props"]["collapsible"] = json!(true);
                    node["props"]["open"] = json!(*state == WorkState::Running || *state == WorkState::Failed);
                    node["children"] = json!(items);
                }
                node
            }
            WorkCardRow::Task { label, state } => {
                let (icon, status) = state_icon(*state);
                json!({"id": id, "component": "TraceItem", "props": {"title": label, "icon": icon, "status": status, "size": "sm"}})
            }
            WorkCardRow::Status { label } => json!({"id": id, "component": "Text", "props": {"text": label, "variant": "muted"}}),
        });
    }
    if !rows.is_empty() {
        children.push(json!({"id": "rows", "component": "Trace", "props": {"size": "sm"}, "children": rows}));
    }
    if card.reserve > 0.0 {
        children.push(json!({"id": "reserve", "component": "Box", "style": {"height": card.reserve}}));
    }
    surface(json!({"id": "root", "component": "Card", "props": {"padded": true, "style": {"width": "100%"}}, "style": {"width": "100%"}, "children": children}))
}

fn surface(root: Value) -> Value {
    json!({"version": eui_core::catalog::A2UI_VERSION, "root": root, "data": {}})
}

/// `blocks` into the chat's `rows` (each row's time in `times`, epoch ms;
/// a row without one keeps its predecessor's): a block before the first
/// row newer than it, after the last otherwise. With older messages still
/// unloaded (`more`), a block older than the first row stays out (it
/// belongs to that history). Returns the hosts' surfaces by row id.
pub(crate) fn interleave(
    rows: &mut Vec<uicore_model::chat::ChatRowInput>,
    times: &[Option<i64>],
    blocks: Vec<Block>,
    more: bool,
    indent: u32,
) -> serde_json::Map<String, Value> {
    let mut known = Vec::with_capacity(times.len());
    let mut last = None;
    for time in times {
        last = time.or(last);
        known.push(last);
    }
    let first = known.iter().flatten().next().copied();
    let mut hosts = serde_json::Map::new();
    let mut placed: Vec<(usize, Block)> = Vec::new();
    let mut prev_at: Option<i64> = None;
    for mut block in blocks {
        block.at = block.at.or(prev_at);
        prev_at = block.at;
        let Some(at) = block.at else { continue };
        if more && first.is_some_and(|first| at < first) {
            continue;
        }
        let index = known.iter().position(|time| time.is_some_and(|time| time > at)).unwrap_or(rows.len());
        placed.push((index, block));
    }
    // Back to front, so earlier indices hold; equal indices keep their order.
    for (index, block) in placed.into_iter().rev() {
        let mut surface = block.surface;
        if indent > 0 {
            surface["root"] = json!({"id": "indent", "component": "Box", "style": {"paddingLeft": indent, "paddingTop": 8, "paddingBottom": 4, "width": "100%", "display": "flex", "flexDirection": "column", "alignItems": "stretch"}, "children": [surface["root"].take()]});
        }
        hosts.insert(block.key.clone(), surface);
        rows.insert(index, uicore_model::chat::ChatRowInput::Host { id: block.key });
    }
    hosts
}

#[cfg(test)]
mod tests {
    use super::*;
    use steer::frames::{ToolKind, ToolUpdateStatus};
    use uicore_model::chat::ChatRowInput;

    fn tool(id: &str, kind: ToolKind, detail: &str, at: i64) -> ActivityEvent {
        serde_json::from_value(json!({"kind": "tool", "name": "Bash", "detail": detail, "id": id, "toolKind": kind.as_str(), "at": at})).expect("a tool event")
    }

    fn settle(id: &str, failed: bool, output: Option<&str>) -> ActivityEvent {
        ActivityEvent::ToolUpdate {
            id: id.into(),
            status: Some(if failed { ToolUpdateStatus::Failed } else { ToolUpdateStatus::Completed }),
            diff: None,
            output: output.map(str::to_string),
            at: None,
            preview: None,
            script: None,
        }
    }

    fn said(text: &str, at: i64) -> ActivityEvent {
        serde_json::from_value(json!({"kind": "narration", "text": text, "at": at})).expect("a narration")
    }

    #[test]
    fn a_run_between_messages_is_one_trace() {
        let events = vec![
            tool("t1", ToolKind::Execute, "bun test", 100),
            settle("t1", true, Some("1 failed")),
            tool("t2", ToolKind::Read, "a.rs", 110),
            settle("t2", false, None),
            said("Fixed it.", 120),
            tool("t3", ToolKind::Execute, "bun test", 130),
        ];
        let blocks = blocks(&events, true, 200);
        assert_eq!(blocks.len(), 2, "the narration ends the first run");
        assert_eq!(blocks[0].key, "work:t1");
        assert_eq!(blocks[0].at, Some(100));
        let group = &blocks[0].surface["root"]["children"][0];
        assert_eq!(group["component"], "TraceItem");
        assert_eq!(group["props"]["status"], "error", "a failed call marks its run");
        assert_eq!(group["children"].as_array().map(Vec::len), Some(2));
        let ran = &group["children"][0];
        assert_eq!(ran["props"]["title"], "Ran bun test");
        assert_eq!(ran["children"][0]["component"], "CodeBlock");
        assert_eq!(ran["children"][0]["props"]["variant"], "destructive");
        let running = &blocks[1].surface["root"]["children"][0];
        assert_eq!(running["props"]["title"], "Running bun test");
        assert_eq!(running["props"]["status"], "running");
        // The session stopped: nothing runs any more.
        let settled = super::blocks(&events, false, 200);
        assert_eq!(settled[1].surface["root"]["children"][0]["props"]["status"], "done");
    }

    #[test]
    fn an_edit_opens_on_a_diff_per_file() {
        let edited = |diff: &str| ActivityEvent::ToolUpdate { id: "e1".into(), status: Some(ToolUpdateStatus::Completed), diff: Some(diff.into()), output: None, at: None, preview: None, script: None };
        let events = vec![tool("e1", ToolKind::Edit, "src/lib.rs", 100), edited("@@ -1 +1 @@\n-a\n+b\n")];
        let line = &blocks(&events, false, 200)[0].surface["root"]["children"][0];
        assert_eq!(line["children"][0]["component"], "Diff", "a hunks-only diff is the edited file's");
        assert_eq!(line["children"][0]["props"]["path"], "src/lib.rs");
        assert_eq!(line["children"][0]["props"]["maxLines"], DIFF_LINES);
        let events = vec![tool("e1", ToolKind::Edit, "", 100), edited("@@ -1 +1 @@\n-a\n+b\n")];
        let line = &blocks(&events, false, 200)[0].surface["root"]["children"][0];
        assert_eq!(line["children"][0]["component"], "CodeBlock", "no file to name: the text as it came");
    }

    #[test]
    fn blocks_sit_before_the_first_newer_message() {
        let row = |id: &str| ChatRowInput::Line { id: id.into(), icon: String::new(), text: id.into() };
        let block = |key: &str, at: i64| Block { key: key.into(), at: Some(at), surface: json!({"root": {"id": "root"}, "data": {}}) };
        let mut rows = vec![row("m1"), row("m2"), row("m3")];
        let hosts = interleave(&mut rows, &[Some(100), None, Some(300)], vec![block("work:a", 50), block("work:b", 150), block("work:c", 400)], false, 40);
        let ids: Vec<String> = rows
            .iter()
            .map(|row| match row {
                ChatRowInput::Line { id, .. } | ChatRowInput::Host { id } => id.clone(),
                _ => String::new(),
            })
            .collect();
        assert_eq!(ids, ["work:a", "m1", "m2", "work:b", "m3", "work:c"]);
        assert_eq!(hosts["work:b"]["root"]["style"]["paddingLeft"], 40);
        // Older history not loaded yet: its work waits with it.
        let mut rows = vec![row("m1")];
        interleave(&mut rows, &[Some(100)], vec![block("work:a", 50)], true, 0);
        assert_eq!(rows.len(), 1);
    }
}
