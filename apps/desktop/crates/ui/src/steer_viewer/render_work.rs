//! Rendering the working row, the workflow card and the queue strips.

use super::*;

impl SteerSessionView {
    // ── EXP-850: the working row, the workflow card, the strips ───────────

    /// §5 — the synthetic trailing row: the turn's verb (or the running
    /// workflow's caption) with its duration and token count, under the
    /// RUNNING AGENT's working mark — EXP-1191: the very spark the sidebar's
    /// Running rows and the tabs draw ([`crate::coding_selects::agent_working_mark`];
    /// codex and an external agent keep the pulse).
    ///
    /// gpui exposes no OS reduce-motion signal (see `theme::motion`), so the
    /// animation is unconditional here; the hook, if one is ever wanted, is
    /// the shared settings file, not a speculative flag.
    pub(super) fn render_working_row(&self, cx: &mut gpui::Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        tool_text(h_flex())
            .w_full()
            .min_w_0()
            .gap_2()
            .items_center()
            .child(
                div()
                    .text_color(muted)
                    .child(crate::coding_selects::agent_working_mark(self.builtin_agent(), 12.)),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(muted)
                    .child(SharedString::from(self.working_caption())),
            )
            .into_any_element()
    }

    /// EXP-1240 — THE Work card of a workflow, rendered in place of its
    /// `Workflow` tool row (§3): the contract model over the latest-wins
    /// payload, the §4 duplicate warnings as its footer. A lane opens that
    /// agent's transcript.
    pub(super) fn render_workflow_card(
        &self,
        workflow: &steer::WorkflowState,
        call: Option<&FeedItem>,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        // EXP-1259 #11: elapsed from the `Workflow` call's start to its
        // settle (to now while it runs); without the call's stamps, the sum
        // of its phases' spans (the web's fallback).
        let (started_at, settled_at) = match call.map(|item| &item.kind) {
            Some(FeedKind::Tool { started_at, settled_at, .. }) => (*started_at, *settled_at),
            _ => (None, None),
        };
        let elapsed_ms = work_elapsed_ms(
            started_at,
            settled_at,
            workflow.status == steer::WorkflowStatus::Running,
            now_epoch_ms(),
        )
        .or_else(|| workflow_span_ms(workflow));
        let input = steer::work_card::WorkCardInput::from_workflow(workflow, elapsed_ms);
        let card = steer::work_card::work_card(&input);
        // #EXP-2630 HOLD: the tallest rows this run, kept by the workflow's id.
        let hold = {
            let mut holds = self.work_holds.borrow_mut();
            let hold = steer::work_card::hold(holds.get(&workflow.id).copied().unwrap_or(0.0), &card);
            if hold > 0.0 {
                holds.insert(workflow.id.clone(), hold);
            } else {
                holds.remove(&workflow.id);
            }
            hold
        };
        let behind = steer::work_card::work_card_lanes(&input);
        // The agent id behind every lane, row-aligned like the lanes.
        let agent_ids: Vec<Vec<Option<String>>> = behind
            .iter()
            .map(|lanes| {
                lanes
                    .iter()
                    .map(|(index, _)| {
                        workflow
                            .agents
                            .iter()
                            .find(|agent| agent.index == *index)
                            .and_then(|agent| agent.agent_id.clone())
                    })
                    .collect()
            })
            .collect();
        let lanes = behind
            .into_iter()
            .map(|lanes| lanes.into_iter().map(|(_, lane)| lane).collect())
            .collect();
        let entity = cx.entity().downgrade();
        let workflow_id = workflow.id.clone();
        let on_toggle_folded: crate::work_card::CardClick = {
            let entity = entity.clone();
            std::rc::Rc::new(move |_window, cx| {
                let workflow_id = workflow_id.clone();
                let _ = entity.update(cx, |this, cx| {
                    if !this.open_work_folds.remove(&workflow_id) {
                        this.open_work_folds.insert(workflow_id);
                    }
                    cx.notify();
                });
            })
        };
        let on_lane: Option<crate::work_card::LaneClick> = agent_ids
            .iter()
            .flatten()
            .any(Option::is_some)
            .then(|| {
                let entity = entity.clone();
                std::rc::Rc::new(move |(row, lane): (usize, usize), window: &mut Window, cx: &mut App| {
                    let Some(Some(agent_id)) = agent_ids.get(row).and_then(|lanes| lanes.get(lane))
                    else {
                        return;
                    };
                    let agent_id = agent_id.clone();
                    let _ = entity.update(cx, |this, cx| this.open_lane(agent_id, window, cx));
                }) as crate::work_card::LaneClick
            });
        let footer = self
            .workflow_duplicates(&workflow.id)
            .iter()
            .map(|warning| self.render_duplicate_row(warning, cx))
            .collect();
        crate::work_card::work_card(
            crate::work_card::WorkCardProps {
                id: SharedString::from(format!("steer-work-{}", workflow.id)),
                card: &card,
                lanes,
                folded_open: self.open_work_folds.contains(&workflow.id),
                hold,
                on_toggle_folded: Some(on_toggle_folded),
                on_lane,
                on_card: None,
                footer,
            },
            cx,
        )
    }

    /// EXP-1240 — open a lane's (a subagent's, a workflow agent's)
    /// transcript in the existing nested view: its subagent tab.
    pub(super) fn open_lane(&mut self, subagent_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.focus_subagent(Some(subagent_id), cx);
        window.refresh();
    }

    /// §4 — the amber duplicate warning: the wire's own sentence, verbatim.
    pub(super) fn render_duplicate_row(
        &self,
        warning: &crate::session_rows::DuplicateWarning,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let amber = theme::tokens::YELLOW.to_hsla();
        let _ = cx;
        tool_text(h_flex())
            .w_full()
            .min_w_0()
            .gap_1p5()
            .items_start()
            .child(
                div().mt(px(2.)).flex_shrink_0().child(
                    Icon::new(registry::UI_WARNING)
                        .xsmall()
                        .text_color(amber.opacity(0.9)),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_2xs()
                    .text_color(amber.opacity(0.9))
                    .child(SharedString::from(warning.detail.clone())),
            )
            .into_any_element()
    }

    /// EXP-1321/1324 — THE Queue (`fixtures/task-queue.json`): ONE block at
    /// the bottom of the transcript, in its reading column, right above the
    /// queued-messages strip. Two Trace collapsibles at size sm: "n to do"
    /// (open: the running work shimmering, then the pending tasks dimmed)
    /// and "n completed" (folded, its lines dimmed). It replaced the
    /// background-task + "Waiting on" lines and the Work card's `tasks`
    /// variant. A background item's elapsed time ticks once a second.
    /// EXP-1321: THE Queue's model over this view's relay state.
    pub(super) fn task_queue_model(&self) -> Option<steer::task_queue::TaskQueue> {
        let input = crate::session_rows::task_queue_input(
            self.feed.task_list(),
            self.feed.background_tasks(),
            self.queue_waits.clone(),
            &self.background_seen,
            now_epoch_ms(),
        );
        steer::task_queue::task_queue(&input)
    }

    /// N-12: THE Queue's Trace, the `tasks` DockCard's sheet body: the todo
    /// items (no title line of their own), then "n completed" folded.
    pub(super) fn render_task_queue(&self, window: &Window, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        use steer::task_queue::{test_ids, TaskQueueItemState, TaskQueueSection};
        let queue = self.task_queue_model()?;
        let lines = |section: &TaskQueueSection, cx: &App| {
            trace_stack(
                section
                    .items
                    .iter()
                    .map(|item| {
                        let status = match item.state {
                            TaskQueueItemState::Running => Some(steer::trace::TraceStatus::Running),
                            TaskQueueItemState::Pending | TaskQueueItemState::Done => Some(steer::trace::TraceStatus::Pending),
                        };
                        trace_line(
                            TraceLine::new(
                                SharedString::from(format!("steer-queue-{}", item.key)),
                                Icon::from(crate::trace::trace_icon(&item.icon)),
                                item.label.clone(),
                            )
                            .description(item.description.clone())
                            .status(status),
                            window,
                            cx,
                        )
                    })
                    .collect(),
                TraceSize::Sm,
            )
            .into_any_element()
        };
        // The todo items sit right under the sheet's header, which IS the
        // todo title (task-queue.json: one title, never two).
        let todo = div().id(test_ids::TODO).w_full().child(lines(&queue.todo, cx));
        let completed = queue.completed.as_ref().map(|section| {
            let open = self.queue_completed_open;
            let entity = cx.entity().downgrade();
            div().id(test_ids::COMPLETED).w_full().child(trace_collapsible(
                TraceLine::new(
                    "steer-queue-completed-line",
                    Icon::from(crate::trace::trace_icon(&section.icon)),
                    section.title.clone(),
                ),
                open,
                move |_, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        this.queue_completed_open = !this.queue_completed_open;
                        cx.notify();
                    });
                },
                open.then(|| lines(section, cx)),
                window,
                cx,
            ))
        });
        let block = v_flex()
            .id(test_ids::QUEUE)
            .w_full()
            .min_w_0()
            .gap(px(TraceSize::Sm.geometry().line_gap))
            .child(todo)
            .children(completed);
        Some(block.into_any_element())
    }

    /// EXP-861: the messages the agent has not read yet — held behind an
    /// open compaction, or sent mid-turn and awaiting the agent's replay
    /// (EXP-873) — one line each, directly above the composer. A held line
    /// carries a × that revokes it and hands the text back to an empty
    /// draft; a sent one cannot be taken back from the agent (only Stop
    /// does), so it draws none. The same strip recipe as the background
    /// tasks; absent while nothing is unread.
    pub(super) fn render_queue_strip(&self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let queued = self.feed.queue();
        if queued.is_empty() {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        let mut column = v_flex()
            .id("steer-queue-strip")
            .w_full()
            .min_w_0()
            .gap_0p5()
            .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new(QUEUE_STRIP_TITLE).build(window, cx));
        for message in queued.iter() {
            let id = message.id.clone();
            let text = message.text.clone();
            let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let mut row = tool_text(h_flex())
                .w_full()
                .min_w_0()
                .gap_1p5()
                .items_center()
                .text_color(muted)
                .child(
                    Icon::new(registry::UI_QUEUED)
                        .xsmall()
                        .text_color(muted.opacity(0.7)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(line)),
                );
            if !message.sent {
                // EXP-1317: keyed on the message, the native tooltip dies
                // with the X when the line is consumed.
                let button_id = id.clone();
                row = row.child(crate::session_chat::unqueue_button(
                    "steer-unqueue",
                    &button_id,
                    true,
                    cx,
                    cx.listener(move |this, _, window, cx| {
                        this.unqueue(&id, &text, window, cx);
                    }),
                ));
            }
            column = column.child(row);
        }
        Some(column.into_any_element())
    }

    /// EXP-861: the × on a queued line. Local run → the engine drops it;
    /// remote → the `unqueue` frame. The line goes at once (the device's next
    /// `queue` frame is the truth), and an EMPTY draft takes the text back so
    /// it can be edited and re-sent — the CLI's "edit queued message".
    pub(super) fn unqueue(&mut self, id: &str, text: &str, window: &mut Window, cx: &mut gpui::Context<Self>) {
        // EXP-1294: a queued line that IS a `messages` row the device has not
        // consumed is revoked in that row (`sessions.unqueue`); the live
        // layer revokes only what no row carries.
        let row_queued = crate::session_data::messages_of_session(&self.session_id, cx)
            .iter()
            .any(|message| message.id == id && message.is_queued());
        if row_queued {
            let Some(trpc) = crate::queries::trpc_client(cx) else {
                crate::action_error::failed_action("remove", "the message", None, cx);
                return;
            };
            let message_id = id.to_string();
            cx.spawn(async move |_, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { api::sessions::unqueue(&trpc, &message_id) })
                    .await;
                if let Err(err) = result {
                    let _ = cx.update(|cx| {
                        crate::action_error::failed_action_err("remove", "the message", &err, cx);
                    });
                }
            })
            .detach();
        } else {
            match &self.source {
                FeedSource::Local { session } => session.unqueue(id),
                FeedSource::Replay { .. } | FeedSource::Journal { .. } => return,
                FeedSource::Remote { handle } => {
                    if !handle
                        .as_ref()
                        .is_some_and(|handle| handle.send_unqueue(id))
                    {
                        self.notice = Some(SharedString::from(NOT_CONNECTED));
                        cx.notify();
                        return;
                    }
                }
            }
        }
        self.feed.remove_queued(id);
        if self.input.read(cx).value().trim().is_empty() {
            let draft = text.to_string();
            self.input
                .update(cx, |state, cx| state.set_value(draft, window, cx));
        }
        cx.notify();
    }
}
