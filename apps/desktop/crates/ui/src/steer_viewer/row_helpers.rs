//! Free helpers of the row renderers.

use super::*;

/// #EXP-1383: a view over a FINISHED local engine follows a LIVE one hosting
/// the same session (the restarted agent); a live engine of its own stays.
pub(super) fn follows_engine(current_done: bool, next_done: bool) -> bool {
    current_done && !next_done
}

pub(super) fn centered(children: Vec<AnyElement>) -> AnyElement {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .p_6()
        .text_center()
        .children(children)
        .into_any_element()
}

/// One run of a marker-carrying message: prose, or one `[Image #N]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MarkerSegment {
    Text(String),
    Marker(u32),
}

/// The largest char boundary at or before `at` (and never past the end) —
/// gpui carries the caret as a BYTE offset, and a renumbered draft is shorter
/// than the one the offset was taken from.
/// Whether `number` names one of a message's `count` embeds — the web rule:
/// markers are 1-based and a number outside the range references nothing, so
/// it is not a chip, it is the text the sender typed.
pub(crate) fn image_marker_in_range(number: u32, count: usize) -> bool {
    number >= 1 && (number as usize) <= count
}

/// Split ONE LINE of a message's prose on its `[Image #N]` markers, keeping
/// order. `count` is how many embeds the message carries: a marker outside
/// `1..=count` is not a marker at all and folds back into the surrounding
/// prose run verbatim.
///
/// Seam trimming takes SPACES AND TABS only, never newlines — the flow that
/// renders these puts a 4px gap between the runs, so a preserved seam space
/// would double it, but a swallowed line break would silently reflow the
/// message. (Callers split on `\n` first, so a newline should not reach here
/// at all; the rule is explicit so it stays true if one ever does.)
///
/// The token is the shared contract's ([`steer::image_marker`]); anything
/// that is not exactly `[Image #<digits>]` stays prose.
pub(crate) fn split_image_markers(text: &str, count: usize) -> Vec<MarkerSegment> {
    const OPEN: &str = "[Image #";
    let mut runs: Vec<MarkerSegment> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(OPEN) {
        let after = &rest[start + OPEN.len()..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        let closed = !digits.is_empty() && after[digits.len()..].starts_with(']');
        let number = closed
            .then(|| digits.parse::<u32>().ok())
            .flatten()
            .filter(|number| image_marker_in_range(*number, count));
        let Some(number) = number else {
            // `[Image #]`, `[Image #x]`, an unterminated token, or a number
            // with no embed behind it: prose. Keep the opener with the run
            // and carry on past it — the digits and `]` fuse back on through
            // the next `push_text`.
            let (head, tail) = rest.split_at(start + OPEN.len());
            push_text(&mut runs, head);
            rest = tail;
            continue;
        };
        push_text(&mut runs, &rest[..start]);
        runs.push(MarkerSegment::Marker(number));
        rest = &after[digits.len() + 1..];
    }
    push_text(&mut runs, rest);
    runs.into_iter()
        .filter_map(|run| match run {
            MarkerSegment::Text(body) => {
                let trimmed = body.trim_matches([' ', '\t']);
                (!trimmed.is_empty()).then(|| MarkerSegment::Text(trimmed.to_string()))
            }
            marker => Some(marker),
        })
        .collect()
}

/// EXP-909 — the account a run hosted HERE is spending, as the launcher
/// recorded it (`runs.json`): its profile id. `None` when this machine has no
/// record of the run (or a legacy one naming none) — and then nothing is
/// guessed, the sheet falls back to the machine's own report.
pub(crate) fn run_account(session_id: &str, cx: &App) -> Option<String> {
    coding::run_registry::get_cached(&crate::coding_flow::coding_data_dir(cx), session_id)
        .and_then(|record| record.account())
}

/// EXP-909 — the one refresh the usage sheet asks for when it OPENS: read the
/// run's own login now, so a run parked on an account nobody else spends does
/// not show numbers from its last turn.
///
/// A run hosted here reads it in-process ([`crate::device_sync::
/// refresh_agent_usage_here`], the polite read); one hosted on another of MY
/// machines gets the `agent_usage_refresh` command — but only while that
/// machine is online and its last fetch is past the shared floor, which is
/// the same gate the Devices page applies. A
/// teammate's machine is never asked: it is not mine to poll.
pub(crate) fn refresh_run_usage(
    session_id: &str,
    device_id: Option<&str>,
    agent: coding::CodingAgent,
    local: bool,
    cx: &mut App,
) {
    if local {
        // No recorded account (a legacy run): the device's last used login.
        let profile = run_account(session_id, cx).unwrap_or_default();
        crate::device_sync::refresh_agent_usage_here(agent, profile, cx);
        return;
    }
    let Some(device_id) = device_id.filter(|id| !id.is_empty()) else {
        return;
    };
    let Some(session_account) = sync::Store::try_global(cx).and_then(|store| {
        store
            .collections()
            .sessions
            .read(cx)
            .get(session_id)
            .map(|row| row.account.clone().unwrap_or_default())
    }) else {
        return;
    };
    let profile = coding::profile_id(Some(session_account.as_str()));
    let now_epoch = chrono::Utc::now().timestamp();
    let Some(row) = crate::usage_bar::device_profile_rows(cx)
        .into_iter()
        .find(|row| row.device_id == device_id && row.agent == agent.id() && row.profile_id == profile)
    else {
        return;
    };
    if !row.mine
        || !row.online
        || crate::usage_bar::refresh_allowed_at(row.usage.as_ref(), now_epoch).is_some()
    {
        return;
    }
    let Some(trpc) = crate::queries::trpc_client(cx) else {
        return;
    };
    let device_id = device_id.to_string();
    let agent_id = agent.id().to_string();
    cx.spawn(async move |cx| {
        // A refusal (a command from the last round still queued) is
        // swallowed: nobody asked for this, and the next open looks again.
        let _ = cx
            .background_executor()
            .spawn(async move {
                api::devices::create_agent_usage_refresh_command(
                    &trpc,
                    &device_id,
                    &agent_id,
                    &profile,
                )
            })
            .await;
    })
    .detach();
}

/// Append a prose run, FUSING it onto the previous one — a token that turned
/// out not to be a marker leaves two halves that are really one run.
pub(super) fn push_text(runs: &mut Vec<MarkerSegment>, body: &str) {
    if body.is_empty() {
        return;
    }
    if let Some(MarkerSegment::Text(previous)) = runs.last_mut() {
        previous.push_str(body);
        return;
    }
    runs.push(MarkerSegment::Text(body.to_string()));
}

/// EXP-787 — the transcript's PROSE rung: narration, a sent message, a card's
/// body. 14/22 from the shared tokens, on every client; the rem-relative
/// `text_sm` these used to take resolved to 12.25px here and to something else
/// on web, so a run read differently per platform.
pub(super) fn body_text<E: Styled>(element: E) -> E {
    element
        .text_size(px(transcript::BODY_SIZE))
        .line_height(px(transcript::BODY_LINE_HEIGHT))
}

/// EXP-787/EXP-927/EXP-1191 — the reading column every part of the
/// conversation takes: THE chat column ([`crate::work_header::CHAT_COLUMN_W`],
/// #EXP-1547: the Dock band's measure, so the composer shares its edges)
/// centred on the PANE exactly like [`crate::issue_detail::centered_column`],
/// its content inset by [`crate::work_header::WORK_GUTTER`]. So transcript
/// text, the user bubbles' right edge, tool / subagent cards, the working
/// row, the conversation tabs, every strip block and the composer box all
/// sit on the header's content box — the same left and right edges as its
/// collapsed title, chips and trailing cluster, at every pane width.
///
/// EXP-927 (§2c "Alignment"): the transcript rows
/// ([`SteerSessionView::transcript_row`]) were the only thing that took it.
/// The conversation TABS and every strip block (task list, tasks and waits,
/// the queue bar) wrap their CONTENT in this too. Only the backgrounds
/// still span the panel.
/// One row in the centred chat column (`CHAT_COLUMN_W` inside the
/// `WORK_GUTTER`) — the transcript's rows and the session header.
pub(crate) fn work_column_row(element: AnyElement) -> gpui::Div {
    h_flex().w_full().justify_center().child(
        div()
            .flex_basis(px(crate::work_header::CHAT_COLUMN_W))
            .flex_shrink(1.)
            .min_w_0()
            .px(px(crate::work_header::WORK_GUTTER))
            .child(element),
    )
}

/// #EXP-1772 (transcript-grouping.json `markersShown`): the main feed's rows
/// minus a system input the agent never answered (THE marker shows only
/// when an agent reply follows it before the next input or marker) and
/// every blank agent turn (no empty bubble). #EXP-1873 + #FEED-317
/// (`feedRows`): a quiet tick is ONE line (its work folded away),
/// consecutive ones collapse onto the last; returns those schedule rows' ids
/// with the `at` of every tick each line covers, oldest first.
pub(crate) fn drop_silent_rows(
    rows: &mut Vec<FeedRowSpec>,
    items: &[steer::feed::FeedItem],
    workflow_ids: &[&str],
) -> HashMap<FeedItemId, Vec<Option<i64>>> {
    use domain::transcript_grouping::{check_in_ticks, feed_input, feed_rows, FeedInput, FeedRowRole, FeedRowShown};
    // #FEED-317: the agent's WORK (a tool line or run, an Exponential tool
    // run, a thought, a subagent line) folds into a quiet tick; a `show`
    // call (its card), a card, a workflow or script card never does.
    let card_call = |item: &steer::feed::FeedItem| {
        item.tool_name().is_some_and(|name| {
            matches!(
                domain::ask_dock::card_call_row(name),
                Some("show" | "session_self_show" | "session_self_plan" | "session_self_ask")
            )
        })
    };
    let kinds: Vec<FeedRowRole> = rows
        .iter()
        .map(|spec| match spec {
            FeedRowSpec::Single { item, .. } => match items.get(*item) {
                Some(item) if item.is_notice() => FeedRowRole::Quiet,
                Some(item) => match &item.kind {
                    FeedKind::UserMessage { text, .. } => match feed_input(text) {
                        // #FEED-254: another session's relayed line with a blank body draws nothing.
                        Some(FeedInput::Relay { body, .. } | FeedInput::Member { body, .. })
                            if domain::transcript_grouping::is_blank_text(&body) =>
                        {
                            FeedRowRole::Blank
                        }
                        Some(FeedInput::Marker { key, .. }) if key == "schedule" => FeedRowRole::Schedule,
                        Some(FeedInput::Marker { .. }) => FeedRowRole::Marker,
                        _ => FeedRowRole::Input,
                    },
                    FeedKind::Narration { text, .. } if domain::transcript_grouping::is_blank_text(text) => FeedRowRole::Blank,
                    FeedKind::Narration { .. } => FeedRowRole::Reply,
                    FeedKind::Tool { .. } if card_call(item) || item.is_script_call() || item.is_workflow_call(workflow_ids) => {
                        FeedRowRole::Other
                    }
                    FeedKind::Tool { .. } | FeedKind::Thought { .. } | FeedKind::Subagent { .. } => FeedRowRole::Work,
                    _ => FeedRowRole::Other,
                },
                None => FeedRowRole::Other,
            },
            FeedRowSpec::ToolRun { .. } | FeedRowSpec::Subagent { .. } => FeedRowRole::Work,
            FeedRowSpec::ExpRun { items: run, .. } if !run.iter().filter_map(|ix| items.get(*ix)).any(card_call) => FeedRowRole::Work,
            _ => FeedRowRole::Other,
        })
        .collect();
    let mut check_ins = HashMap::new();
    if !kinds.iter().any(|kind| matches!(kind, FeedRowRole::Schedule | FeedRowRole::Marker | FeedRowRole::Blank)) {
        return check_ins;
    }
    let shown = feed_rows(&kinds);
    let tick_at = |row: usize| match rows.get(row) {
        Some(FeedRowSpec::Single { item, .. }) => match items.get(*item).map(|item| &item.kind) {
            Some(FeedKind::UserMessage { at, .. }) => *at,
            _ => None,
        },
        _ => None,
    };
    for (index, drawn) in shown.iter().enumerate() {
        if let FeedRowShown::CheckIn(count) = drawn {
            let ticks = check_in_ticks(&kinds, index, *count).into_iter().map(tick_at).collect();
            check_ins.insert(rows[index].id(), ticks);
        }
    }
    let mut keep = shown.iter().map(|drawn| *drawn != FeedRowShown::Hidden);
    rows.retain(|_| keep.next().unwrap_or(true));
    check_ins
}

/// EXP-787 — the transcript's TOOL rung: tool rows, group captions, permission
/// rows, the compaction divider, "Working…". 12/18. The 11px `text_2xs`
/// captions that hang UNDER one of these (a tool's argument, a subagent's
/// status) stay where EXP-698 put them.
/// #NEW-49: the watches sheet's cancel: `sessions.unwatch {sessionId,
/// ids: [watch]}`; the synced row drops it, a refusal = the failed toast.
pub(super) fn unwatch(session_id: &str, watch_id: &str, cx: &mut App) {
    // `Couldn't stop waiting` (dock.json `copy.cancelWatch`).
    let (verb, what) = ("stop", "waiting");
    let Some(trpc) = crate::queries::trpc_client(cx) else {
        crate::action_error::failed_action(verb, what, None, cx);
        return;
    };
    let session_id = session_id.to_string();
    let ids = vec![watch_id.to_string()];
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move { api::sessions::unwatch(&trpc, &session_id, &ids) })
            .await;
        if let Err(err) = result {
            let _ = cx.update(|cx| crate::action_error::failed_action_err(verb, what, &err, cx));
        }
    })
    .detach();
}

pub(super) fn tool_text<E: Styled>(element: E) -> E {
    element
        .text_size(px(transcript::TOOL_SIZE))
        .line_height(px(transcript::TOOL_LINE_HEIGHT))
}

/// EXP-1241: the contract row of the comment call that renders as the
/// comment it posted.
pub(super) const COMMENTS_CREATE_ROW: &str = "comments_create";
/// EXP-1241: the comment card's lead-in, before the issue chip (×4).
pub(crate) const COMMENTED_ON_LABEL: &str = "Commented on";

/// EXP-1279 — what a `codemode__exec` row's Script card is built from: the
/// model input, whether the call failed, and the script source.
///
/// The settle's `tool_update.script` (wire doc §1b, folded into the row by
/// the feed) carries the call log and the source; a row without one (still
/// running, an older host, a script refused before it ran) is the card's
/// "older codemode without a log" case: the title alone, plus the source
/// when that came alone.
pub(super) fn script_card_input(item: &FeedItem) -> (steer::script_card::ScriptCardInput, bool, Option<String>) {
    let FeedKind::Tool { settled, failed, script, .. } = &item.kind else {
        return (steer::script_card::ScriptCardInput::default(), false, None);
    };
    let log = script.as_ref();
    let calls = log.map(|log| {
        log.calls
            .iter()
            .map(|call| steer::script_card::ScriptCall {
                tool: call.tool.clone(),
                subject: call.subject.clone(),
                ok: call.ok,
                ms: call.ms,
            })
            .collect()
    });
    (
        steer::script_card::ScriptCardInput {
            running: !*settled,
            count: log.and_then(|log| log.count).map(u64::from),
            calls,
            elapsed_ms: log.and_then(|log| log.elapsed_ms),
        },
        *failed,
        log.and_then(|log| log.source.clone()),
    )
}

/// EXP-846 — one of OUR MCP calls, as a row.
///
/// A tool whose name resolves to a contract `expToolNames` row
/// (`steer::exp_tool_display`) is the agent working on the PRODUCT, and it reads
/// as such: the Exponential mark instead of the generic tool glyph, the
/// contract's own caption (progressive while it runs, past tense once it
/// settles), the call's subject, and — once settled — a small preview of what it
/// answered with ([`steer::frames::ToolPreview`], published by whoever hosts the
/// run). A FAILED call keeps the generic failed styling and previews nothing:
/// there is no subject to show.
///
/// Every part is optional: the mark plus the caption is a complete row, and a
/// tool that answers `none` never gets more. Mirrored ×4.
///
/// EXP-1172: a `picture` call (`sessions_show`) hangs its `picture` tile (the
/// caller resolved it off the synced results) under the row instead of a
/// preview; none yet = the bare row.
#[allow(clippy::too_many_arguments)]
pub(super) fn exp_tool_call_row(
    id: FeedItemId,
    display: steer::ExpToolDisplay,
    detail: Option<&str>,
    failed: bool,
    settled: bool,
    preview: Option<&steer::frames::ToolPreview>,
    picture: Option<AnyElement>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    // EXP-1324: the sentence + the mark as a Trace line — the contract's
    // caption the title, the subject the description.
    let status = if failed {
        Some(steer::trace::TraceStatus::Error)
    } else if settled {
        None
    } else {
        Some(steer::trace::TraceStatus::Running)
    };
    let header = trace_line(
        TraceLine::new(
            ("steer-exp-tool", id as usize),
            Icon::from(crate::icons::ExpIcon::Logo),
            display.caption.to_string(),
        )
        .description(detail.map(|detail| detail.to_string()))
        .status(status),
        window,
        cx,
    );
    let body = if display.result == steer::exp_tool::result::PICTURE {
        picture
    } else {
        (!failed)
            .then(|| preview.and_then(|preview| exp_tool_preview_row(id, display.result, preview, cx)))
            .flatten()
    };
    match body {
        Some(body) => v_flex()
            .w_full()
            .min_w_0()
            .child(header)
            .child(trace_content(body, TraceSize::Sm, cx))
            .into_any_element(),
        None => header,
    }
}

/// EXP-846 — the settled preview under an Exponential tool row, by contract
/// result kind:
///
/// * `issue` — the SAME hover card an issue-ref pill shows
///   ([`crate::issue_preview::card`]), clickable straight into the issue; an
///   issue that has not synced here (another team's board, a trashed one)
///   degrades to the identifier and title the tool itself reported;
/// * `pr` — a link row opening the pull request in the browser;
/// * `list` — "N results";
/// * `session` / `board` / `action` / `comment` — a name chip;
/// * `none` — nothing: the caption said it all.
///
/// EXP-920: a preview carrying `refs` renders the ENTITY CHIP ROW instead
/// ([`exp_entity_chip_row`]) — one chip per ref group, each with a hover
/// card resolved from the synced store and a click into the entity. A
/// pre-EXP-920 preview (no refs) keeps the single-subject rendering above.
pub(super) fn exp_tool_preview_row(
    id: FeedItemId,
    result: &str,
    preview: &steer::frames::ToolPreview,
    cx: &mut App,
) -> Option<AnyElement> {
    use steer::exp_tool::result as kind;
    if !preview.refs.is_empty() {
        return Some(exp_entity_chip_row(id, &preview.refs, cx));
    }
    let muted = cx.theme().muted_foreground;
    match result {
        kind::ISSUE => {
            let issue_id = preview.id.clone()?;
            if let Some(card) = crate::issue_preview::card(&issue_id, cx) {
                let issue_label = SharedString::from(
                    preview.title.clone().or_else(|| preview.identifier.clone()).unwrap_or_default(),
                );
                return Some(
                    div()
                        .id(("steer-exp-issue", id as usize))
                        .role(gpui::Role::Button)
                        .aria_label(issue_label.clone())
                        .cursor_pointer()
                        .on_click(move |_, window, cx| {
                            crate::navigation::navigate(
                                window,
                                cx,
                                crate::navigation::Screen::IssueDetail {
                                    issue_id: issue_id.clone(),
                                },
                            );
                        })
                        .child(card)
                        .into_any_element(),
                );
            }
            // Not synced here (another team's board, a trashed one): the ONE
            // issue chip over what the answer itself named. EXP-885 — it used
            // to be `exp_preview_chip`, a bare glyph+text row that looked
            // nothing like the chip the SYNCED path hovers into. No status:
            // there is no row here to resolve one from, and a chip must not
            // invent one.
            let identifier = preview
                .identifier
                .clone()
                .map(|identifier| identifier.trim().to_string())
                .filter(|identifier| !identifier.is_empty());
            let title = preview
                .title
                .clone()
                .map(|title| title.trim().to_string())
                .filter(|title| !title.is_empty());
            if identifier.is_none() && title.is_none() {
                return None;
            }
            Some(
                crate::issue_chip::issue_chip(
                    ("steer-exp-issue-chip", id as usize),
                    identifier.unwrap_or_default(),
                    title.unwrap_or_default(),
                )
                .flexible()
                .into_any_element(),
            )
        }
        kind::PR => {
            let url = preview.url.clone().filter(|url| !url.is_empty())?;
            let label = preview
                .identifier
                .clone()
                .filter(|identifier| !identifier.is_empty())
                .unwrap_or_else(|| url.clone());
            Some(
                tool_text(h_flex())
                    .id(("steer-exp-pr", id as usize))
                    .min_w_0()
                    .gap_1p5()
                    .items_center()
                    .cursor_pointer()
                    .text_color(muted)
                    .child(Icon::new(registry::PR_OPEN).xsmall())
                    .child(div().min_w_0().truncate().text_2xs().child(SharedString::from(label)))
                    .child(Icon::new(registry::UI_EXTERNAL_LINK).xsmall())
                    .on_click(move |_, _, cx| crate::settings::open_url(cx, url.clone()))
                    .into_any_element(),
            )
        }
        kind::LIST => preview
            .count
            .map(|count| {
                div()
                    .text_2xs()
                    .text_color(muted)
                    .child(SharedString::from(exp_tool_result_count(count)))
                    .into_any_element()
            }),
        kind::NONE | kind::RESULTS | kind::PICTURE => None,
        // session / board / action / comment: a name chip.
        _ => exp_preview_label(preview).map(|label| exp_preview_chip(registry::CODING_TOOL, label, cx)),
    }
}

/// EXP-920 — the wrapping row of entity chips under a settled Exponential
/// tool row: one [`crate::entity_chip::entity_chip`] per
/// [`domain::entity_preview::group_preview_refs`] group (a `list` ref
/// absorbs the member refs behind it into ONE chip whose card lists them).
/// Hover = the card; click = [`crate::entity_preview::entity_target`], or
/// nothing when the target does not resolve here (a `list`, an unsynced row).
pub(super) fn exp_entity_chip_row(id: FeedItemId, refs: &[steer::EntityRef], cx: &mut App) -> AnyElement {
    let views: Vec<domain::entity_preview::EntityRefView<'_>> =
        refs.iter().map(crate::entity_preview::view).collect();
    let groups = domain::entity_preview::group_preview_refs(&views);
    let mut row = h_flex().w_full().min_w_0().flex_wrap().gap_1().items_center();
    for (index, group) in groups.iter().enumerate() {
        let r#ref = &refs[group.r#ref];
        let members: Vec<steer::EntityRef> =
            group.members.iter().map(|&member| refs[member].clone()).collect();
        let key = format!("steer-exp-entity-{}-{index}", id as usize);
        let mut chip = crate::entity_chip::entity_chip(
            ElementId::from(SharedString::from(key.clone())),
            r#ref,
            &members,
        );
        // A card exists for a synced row, a list, and the one never-synced
        // kind (a slim card); anything else hovers into nothing, so it
        // does not even ask.
        let has_card = matches!(r#ref.kind.as_str(), "list" | "repository")
            || crate::entity_preview::row_facts(&r#ref.kind, &r#ref.id, cx).synced;
        if has_card {
            chip = chip.hover_card(key);
        }
        if let Some(target) = crate::entity_preview::entity_target(&r#ref.kind, &r#ref.id, cx) {
            chip = chip.on_click(move |_, window, cx| crate::entity_preview::open_target(target.clone(), window, cx));
        }
        row = row.child(chip);
    }
    row.into_any_element()
}

/// What a non-issue preview is CALLED: its human identifier, else its title.
pub(super) fn exp_preview_label(preview: &steer::frames::ToolPreview) -> Option<String> {
    preview
        .identifier
        .clone()
        .or_else(|| preview.title.clone())
        .map(|label| label.trim().to_string())
        .filter(|label| !label.is_empty())
}

/// "17 results" — a LIST answer's preview (`1 result` in the singular).
pub(super) fn exp_tool_result_count(count: u32) -> String {
    match count {
        1 => "1 result".to_string(),
        n => format!("{n} results"),
    }
}

/// The quiet chip a non-issue preview renders as.
pub(super) fn exp_preview_chip(icon: crate::icons::ExpIcon, label: String, cx: &App) -> AnyElement {
    tool_text(h_flex())
        .min_w_0()
        .gap_1p5()
        .items_center()
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(icon).xsmall())
        .child(div().min_w_0().truncate().text_2xs().child(SharedString::from(label)))
        .into_any_element()
}
