//! Rendering the subagent strip, the banners and the session dock.

use super::*;

impl SteerSessionView {
    // ── EXP-789: the subagent strip ────────────────────────────────────────

    /// The subagent whose tab is in focus, honoured only while its tab is
    /// still visible (web `activeAgent`): a done subagent's tab lingers
    /// exactly as long as it stays focused, then Main takes over.
    pub(super) fn active_subagent(&self) -> Option<String> {
        let focused = self.focused_subagent.as_deref()?;
        // EXP-884: the derived summaries, not a walk of the run per call.
        steer::feed::visible_subagent_tabs(&self.subagents, Some(focused))
            .iter()
            .any(|agent| agent.subagent_id == focused)
            .then(|| focused.to_string())
    }

    /// Focus a subagent's tab (`None` = Main). The list re-projects on the
    /// next frame and opens on the newest rows of the conversation.
    pub(super) fn focus_subagent(&mut self, subagent_id: Option<String>, cx: &mut gpui::Context<Self>) {
        if self.focused_subagent == subagent_id {
            return;
        }
        self.focused_subagent = subagent_id;
        self.window_from = None;
        self.chat.scroll_to_end();
        cx.notify();
    }

    /// "Main" plus one tab per RUNNING subagent (and the focused one, done or
    /// not); nothing at all while no subagent is running. Under the tabs the
    /// focused conversation's summary line — its type, liveness and detail —
    /// the header the web `AgentConversation` paints over the stream.
    pub(super) fn render_subagent_strip(&self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let active = self.active_subagent();
        let tabs = steer::feed::visible_subagent_tabs(&self.subagents, active.as_deref());
        if tabs.is_empty() {
            return None;
        }
        // THE genUI Tabs: Main, then each subagent (a running one's
        // loading glyph before its label).
        let main = "main";
        let headers = std::iter::once(crate::genui_tabs::TabHeader::new(main, "Main"))
            .chain(tabs.iter().map(|agent| {
                let header = crate::genui_tabs::TabHeader::new(agent.subagent_id.clone(), subagent_label(agent.title.as_deref(), &agent.agent_type));
                if agent.done { header } else { header.icon("ui-loading") }
            }))
            .collect();
        let this = cx.entity().downgrade();
        let on_event = crate::genui_tabs::GenuiTabs::on_change(move |value, _, cx| {
            let subagent_id = (value != main).then_some(value);
            let _ = this.update(cx, |this, cx| this.focus_subagent(subagent_id, cx));
        });
        let strip = div().w_full().min_w_0().py_1().child(
            crate::genui_tabs::GenuiTabs::new(format!("steer-subagent-tabs-{}", cx.entity_id()), "steer-subagent-tabs", headers, active.clone().unwrap_or_else(|| main.to_string()), on_event).render(),
        );
        let summary = active
            .as_deref()
            .and_then(|id| self.subagents.iter().find(|agent| agent.subagent_id == id));
        // EXP-927: the tabs sit in the transcript's reading column, like
        // every strip block ([`work_column_row`]). EXP-1191: no hairline
        // under them (web parity).
        let column = v_flex()
            .w_full()
            .min_w_0()
            .child(strip)
            .when_some(summary, |this, summary| {
                this.child(
                    tool_text(h_flex())
                        .w_full()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .pb_1p5()
                        .text_color(muted)
                        .child(Icon::new(registry::CODING_SUBAGENT).xsmall())
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(cx.theme().foreground)
                                .child(SharedString::from(subagent_label(
                                    summary.title.as_deref(),
                                    &summary.agent_type,
                                ))),
                        )
                        .when_some(
                            subagent_type_caption(summary.title.as_deref(), &summary.agent_type),
                            |this, agent_type| {
                                this.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_2xs()
                                        .child(SharedString::from(agent_type)),
                                )
                            },
                        )
                        .when(!summary.done, |this| this.child(Spinner::new().icon(crate::icons::registry::UI_LOADING).xsmall()))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_2xs()
                                .child(SharedString::from(subagent_caption(
                                    summary.done,
                                    summary.tool_count,
                                    // EXP-849: the projection carries the
                                    // `toolGroupSummary` now, so the strip says
                                    // what the subagent DID instead of how many
                                    // calls it made — the same caption its
                                    // inline group row wears.
                                    summary.tool_summary.as_deref(),
                                ))),
                        )
                        .when_some(summary.detail.clone(), |this, detail| {
                            this.child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_2xs()
                                    .child(SharedString::from(detail)),
                            )
                        }),
                )
            });
        Some(
            div()
                .w_full()
                .flex_shrink_0()
                .child(work_column_row(column.into_any_element()))
                .into_any_element(),
        )
    }

    /// EXP-831: whether the status stack currently shows a rate-limit wall
    /// — the stale tick repaints while one is up, so its countdown moves and
    /// it drops itself once the reset is behind us.
    pub(super) fn rate_limit_wall_showing(&self, now_ms: i64) -> bool {
        self.feed.rate_limit().is_some_and(|limit| {
            rate_limit_is_wall(&limit.status, limit.message.as_deref())
                && !steer::rate_limit_expired(limit.resets_at, now_ms)
        })
    }

    /// EXP-849 — "Switch account" over the rate-limit wall: the same account
    /// rows the session's usage readout shows, in a popover off a primary
    /// button. `None` when nothing could take the run (not claude, one login,
    /// a remote run whose machine this client cannot resolve) — a button that
    /// can only ever explain itself is worse than no button.
    pub(super) fn switch_account_control(&self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        // NEW-1 (web `agent-session`): only a USAGE wall is lifted by
        // another login; a watchdog flag (device offline, not picked up,
        // stuck) offers no switch.
        if self
            .row
            .as_ref()
            .is_some_and(|row| row.blocked.is_some() && !domain::session_tree::is_usage_wall(row))
        {
            return None;
        }
        let agent = self.builtin_agent()?;
        let context = crate::account_switch::SwitchContext {
            session_id: self.session_id.to_string(),
            device_id: self.session_row().and_then(|row| row.device_id.clone()),
            local: self.is_local(),
            agent,
            // A walled run is stalled, not mid-turn (`working_now` vetoes on
            // the wall), but ask anyway: the one authority stays the one
            // authority.
            working: self.working_now(),
        };
        // Ask once whether there is anything to offer, then let the popover
        // re-render the rows itself: an `AnyElement` is consumed when it is
        // painted, so the content closure has to build its own.
        context.render(cx)?;
        Some(
            // Pushed to the row's right edge. The wrapper carries it: a
            // Popover's own style paints its CONTENT panel, not the trigger.
            div()
                .ml_auto()
                .flex_shrink_0()
                .child(
                    gpui_component::popover::Popover::new("steer-switch-account")
                        .p_2()
                        // The web `<Pill size="sm" mode="action" primary>`: the
                        // surface's PRIMARY pill recipe (a `Button`, so it stays a
                        // `Selectable` popover trigger).
                        .trigger(
                            crate::surface::glass_pill_button_primary(
                                "steer-switch-account-trigger",
                                crate::surface::PillSize::Sm,
                            )
                            .cursor_pointer()
                            .icon(Icon::new(registry::UI_SWAP).xsmall().text_color(cx.theme().primary_foreground))
                            .label(crate::account_switch::WALL_SWITCH_LABEL),
                        )
                        .content(move |_, _window, cx| context.render(cx).unwrap_or_else(|| gpui::Empty.into_any_element())),
                )
                .into_any_element(),
        )
    }

    /// #EXP-2370 (weekly-usage.json `alert`): the week is used up on the
    /// Exponential AI account — the inline Alert (warning glyph, title, the
    /// reset line on M, then its buttons in a row: the first primary, the
    /// rest outline). `upgrade` opens the pricing page; `ownAccount` = THE
    /// session account switch (the usage wall's picker). #EXP-2369
    /// (cloud-device.json "AT A SESSION"): ONE Alert in this slot,
    /// `sessionAlert` picks it: the session's cloud device with its hours used
    /// up draws ITS `limitAlert` (testId `cloud-device-limit`, the same
    /// buttons) and wins over the weekly one.
    pub(super) fn limit_alert(&self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let spec = &*domain::weekly_usage::WEEKLY_USAGE;
        let device_id = self.session_row().and_then(|row| row.device_id.clone());
        let (state, cloud) = crate::cloud_device::session_alert(&self.session_id, device_id.as_deref(), cx);
        if cloud.is_some() {
            // Redraw on the cloud_devices deltas (hours used up, a new period).
            crate::cloud_device::CloudDeviceSource::watch(cx);
        }
        let (test_id, title, detail, actions): (String, String, Option<String>, Vec<(String, String)>) = match state.alert? {
            domain::cloud_device::SessionAlertKind::Cloud => {
                let alert = cloud?.limit_alert()?;
                let actions = alert.actions.into_iter().map(|action| (action.key, action.label)).collect();
                (crate::cloud_device::LIMIT_TEST_ID.to_string(), alert.title, None, actions)
            }
            domain::cloud_device::SessionAlertKind::Weekly => {
                let alert = crate::weekly_usage::view(&self.session_id)?.alert?;
                let actions = alert.actions.into_iter().map(|action| (action.id, action.label)).collect();
                (spec.test_ids.alert.clone(), alert.title, alert.detail, actions)
            }
        };
        let switch = self.builtin_agent().map(|agent| crate::account_switch::SwitchContext {
            session_id: self.session_id.to_string(),
            device_id,
            local: self.is_local(),
            agent,
            working: self.working_now(),
        });
        Some(crate::weekly_usage::dock_limit_alert(&test_id, title, detail, actions, switch, cx))
    }

    /// N-12: the session view's status strips as THE Dock's banner cards
    /// (dock.json `banner`: the host's words and tone; web
    /// `useSessionDock`): a replay, a failed end, an unavailable relay, a
    /// dropped stream (Reconnect), the agent starting, the rate-limit wall (Switch account), compacting, a notice.
    pub(super) fn dock_banners(&self, cx: &App) -> Vec<domain::dock::DockSource> {
        use domain::dock::{DockSource, DockTint};
        let banner = |id: &str, icon: &str, label: &str, text: String, tone: DockTint, action: Option<&str>| DockSource::Banner {
            id: id.to_string(),
            icon: icon.to_string(),
            label: label.to_string(),
            text,
            tone,
            action: action.map(str::to_string),
        };
        let mut out = Vec::new();
        let paused = self.paused(cx);
        if self.source.read_only() && !matches!(self.phase, ViewerPhase::Ended { .. }) {
            out.push(banner("replay", "ui-info", "Replay", REPLAY_BANNER.to_string(), DockTint::Muted, None));
        } else if !self.hide_empty_replay
            && self.feed.is_empty()
            && !self.is_local()
            && self.session_over()
            && !self.phase.is_device_offline()
        {
            out.push(banner("replay", "ui-info", "Replay", REPLAY_EMPTY_BANNER.to_string(), DockTint::Muted, None));
        }
        match &self.phase {
            ViewerPhase::Ended { outcome } => {
                if let Some(text) = ended_banner(outcome.as_deref()) {
                    out.push(banner("ended", "ui-error", "Failed", text, DockTint::Warning, None));
                }
            }
            ViewerPhase::Unauthorized { detail } => out.push(banner(
                "unavailable",
                "ui-info",
                "Unavailable",
                detail.clone().unwrap_or_else(|| STEER_UNAVAILABLE_DETAIL.to_string()),
                DockTint::Muted,
                None,
            )),
            ViewerPhase::Reconnecting if !paused => out.push(banner(
                "closed",
                "ui-refresh",
                "Connection lost",
                "Connection lost.".to_string(),
                DockTint::Muted,
                Some("Reconnect"),
            )),
            // #EXP-1405: an idle row's transcript waits for its next turn,
            // not for a start: only a busy run is "starting".
            ViewerPhase::Starting
                if !paused
                    && !self.feed.is_empty()
                    && !self.journal_seeded
                    && self.row.as_ref().is_some_and(|row| row.busy) =>
            {
                out.push(banner(
                    "starting",
                    "ui-loading",
                    "Starting",
                    "The agent is starting. Waiting for the live stream…".to_string(),
                    DockTint::Muted,
                    None,
                ))
            }
            _ => {}
        }
        // EXP-1374 (session-card.json `banner`): a background or queued
        // session's own card. S-3: no paused strip and no interrupted card;
        // #EXP-1703: a device that stayed away names itself, with Move.
        let device_label = self.device(cx).label;
        if let Some(session) = self
            .row
            .as_ref()
            .and_then(|row| domain::session_tree::session_banner_on(row, device_label.as_deref()))
        {
            let id = match session.id {
                domain::session_tree::SessionBannerId::Background => "background",
                domain::session_tree::SessionBannerId::Queued => "queued",
                domain::session_tree::SessionBannerId::Offline => "offline",
            };
            let tone = if session.tone == "warning" { DockTint::Warning } else { DockTint::Muted };
            out.push(banner(id, &session.icon, &session.label, session.text, tone, session.action.as_deref()));
        }
        if self.run_open() {
            if let Some(compacting) = self.feed.compacting() {
                let _ = compacting;
                out.push(banner("compacting", "coding-compact", "Compacting", COMPACTING_LABEL.to_string(), DockTint::Muted, None));
            }
            let now_ms = chrono::Utc::now().timestamp_millis();
            if let Some(limit) = self.feed.rate_limit().filter(|_| self.rate_limit_wall_showing(now_ms)) {
                let (message, countdown) = rate_limit_caption(
                    limit.message.as_deref(),
                    limit.resets_at.map(|at| crate::usage_bar::countdown_from_secs((at - now_ms) / 1000)),
                );
                out.push(banner(
                    "rate-limit",
                    "ui-usage",
                    "Rate limit",
                    format!("{message} · {}", rate_limit_detail(countdown)),
                    DockTint::Warning,
                    Some(crate::account_switch::WALL_SWITCH_LABEL),
                ));
            }
        }
        if let Some(notice) = self.notice.clone() {
            out.push(banner("notice", "ui-warning", "Notice", notice.to_string(), DockTint::Warning, None));
        }
        // NEW-53 (voice.json): this conversation's reply is being read aloud
        // (#EXP-2015: or, in a chat, its call session's).
        if let Some(speaking) = etalk_gpui::speak_replies::speaking(cx).filter(|speaking| speaking.shows_in(&self.session_id)) {
            let copy = &etalk::voice::VOICE.copy;
            out.push(banner("speaking", "media-volume-up", &copy.speaking, speaking.title, DockTint::Muted, Some(&copy.stop)));
        }
        // #EXP-1383 (chats.json `agentHint`): an agent chat whose root still
        // runs on instructions older than the agent's current ones.
        if self.agent_hint_agent(cx).is_some() {
            let hint = &domain::chats::CHATS.agent_hint.banner;
            out.push(banner(
                &hint.id,
                &hint.icon,
                &hint.label,
                hint.text.clone(),
                DockTint::Muted,
                Some(&hint.action),
            ));
        }
        out
    }

    /// #EXP-1383 (chats.json `agentHint`): the agent whose chat THIS root is,
    /// while the root fetched its brief before the agent's instructions last
    /// changed (`agent_instructions_changed`); `None` = no hint (a chat, a
    /// child, an agent never stamped, a fresh launch since the edit).
    pub(super) fn agent_hint_agent(&self, cx: &App) -> Option<String> {
        let row = self.row.as_ref()?;
        if row.parent_id.is_some() || row.depth.is_some_and(|depth| depth != 0) {
            return None;
        }
        let agent_id = row.agent_id.as_deref()?;
        let agent = crate::session_data::agent_def(agent_id, cx)?;
        domain::chats::agent_instructions_changed(
            row.agent_instructions_at.as_deref(),
            agent.instructions_updated_at.as_deref(),
        )
        .then(|| agent_id.to_string())
    }

    /// EXP-1191 — the transcript's jump-to-bottom button
    /// ([`crate::controls::jump_to_bottom_button`]): shown while the reader
    /// is scrolled up off the tail of a non-empty feed, centred over the
    /// column, [`crate::controls::JUMP_TO_BOTTOM_GAP`] above the composer
    /// card (the band's `p_2` already gives 8 of it). A click scrolls to the
    /// newest row and re-arms tail follow.
    ///
    /// gpui re-arms the follow itself when a scroll lands back on the end,
    /// but in LAYOUT, after this frame rendered — so a paint-only probe
    /// compares the list's state with what was drawn and asks for ONE
    /// repaint when they differ (the button would otherwise linger).
    pub(super) fn render_jump_to_bottom(
        &self,
        has_rows: bool,
        composer_visible: bool,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        // #EXP-1383 (chats.json FOLLOW + JUMP): the run view reads the same
        // `followSlack` as the chats. #EDE-65 lane O: over the Chat tab's
        // document ([`crate::chat_tab_transcript`]); the probe compares the
        // laid-out list with what this frame drew (the button would linger).
        let following = self.chat.near_tail(cx);
        let shown = has_rows && !following;
        let view = self.chat.view().cloned();
        let entity_id = cx.entity_id();
        let probe = gpui::canvas(
            move |_, _, cx| {
                let Some(view) = view.as_ref() else { return };
                let near = view
                    .read(cx)
                    .scroll_extent(crate::chat_tab_transcript::SCROLL)
                    .is_none_or(|(offset, viewport, content)| {
                        ((content - viewport).max(0.) - offset).max(0.) <= domain::chats::CHATS.transcript.follow_slack
                    });
                if !following && near {
                    cx.defer(move |cx| cx.notify(entity_id));
                }
            },
            |_, _: (), _, _| {},
        )
        .absolute()
        .size_0();
        let band = self.dock.read(cx).band_height();
        let button = shown.then(|| {
            // N-12: over THE Dock's band (its measured height).
            let _ = composer_visible;
            let gap = band + crate::controls::JUMP_TO_BOTTOM_GAP;
            h_flex()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(gap))
                .justify_center()
                .child(
                    // #EXP-2520 THE NEW-MESSAGES HINT (chats.json FOLLOW):
                    // THE count badge (attention) on the circle's top-right.
                    div()
                        .relative()
                        .child(crate::controls::jump_to_bottom_button(
                            "steer-jump-to-bottom",
                            cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.chat.scroll_to_end();
                                cx.notify();
                            }),
                            cx,
                        ))
                        .children(
                            crate::surface::count_badge(self.chat.unseen() as usize, crate::surface::BadgeTone::Attention, cx)
                                .map(|badge| badge.id("steer-jump-to-bottom-hint").absolute().top(px(-4.)).right(px(-6.))),
                        ),
                )
        });
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .child(probe)
            .children(button)
            .into_any_element()
    }

    /// N-12: THE Queue as the `tasks` DockCard reads it; `None` when nothing
    /// is to do or the session is over. #EXP-1545: a chat reads each Live
    /// child's through its own view.
    /// #EXP-1678 (dock.json ONE CHILD STREAM): this viewer as the chat's
    /// child probe reads it, `attached_ms` after the chat attached it.
    pub(crate) fn probe_stream(&self, attached_ms: u64) -> domain::dock::ChildStream {
        use domain::dock::{ChildStream, ChildStreamPhase};
        let phase = match &self.phase {
            ViewerPhase::Connecting | ViewerPhase::Reconnecting => ChildStreamPhase::Connecting,
            ViewerPhase::Live => ChildStreamPhase::Live,
            ViewerPhase::Starting => ChildStreamPhase::Starting,
            ViewerPhase::Ended { .. } => ChildStreamPhase::Ended,
            ViewerPhase::Unauthorized { .. } => ChildStreamPhase::Closed,
        };
        ChildStream { phase, replayed: self.replayed, attached_ms }
    }

    /// #EXP-1545 (`chatDockQueue` ×4): a ROOT's view shows the Queue of the
    /// Live child its chat picked (`None` = its own) in THE Dock's `tasks`
    /// card, named in its caption, its sheet that child's Trace.
    pub(crate) fn set_queue_from(&mut self, from: Option<(Entity<SteerSessionView>, String)>) {
        self.queue_from = from;
    }

    /// #EXP-2293: a root's band = THE TREE's waiting asks (ask-dock
    /// `chatPendingAsks`), handed in by its chat.
    pub(crate) fn set_tree_asks(&mut self, asks: Option<Vec<(domain::session_tree::SessionChatRow, Option<String>)>>) {
        self.tree_asks = asks;
    }

    /// #EXP-2293: the asks THE band holds, Conversation order, each with the
    /// asking child's name (`None` = this session's own).
    pub(crate) fn band_asks(&self) -> Vec<(domain::session_tree::SessionChatRow, Option<String>)> {
        match (&self.tree_asks, self.tree_scope) {
            (Some(asks), true) => asks.clone(),
            _ => self.own_asks.iter().cloned().map(|row| (row, None)).collect(),
        }
    }

    pub(crate) fn dock_queue(&self) -> Option<domain::dock::DockQueue> {
        use domain::dock::{DockQueue, DockQueueCompleted, DockQueueItem, DockQueueTodo};
        // #EXP-1538: a session that is over shows none of the stream's slots.
        self.task_queue_model().filter(|_| self.run_open()).map(|queue| DockQueue {
            todo: DockQueueTodo {
                title: queue.todo.title.clone(),
                items: queue
                    .todo
                    .items
                    .iter()
                    .map(|item| DockQueueItem {
                        label: item.label.clone(),
                        description: item.description.clone(),
                        state: format!("{:?}", item.state).to_lowercase(),
                    })
                    .collect(),
            },
            completed: queue.completed.as_ref().map(|section| DockQueueCompleted { title: section.title.clone() }),
        })
    }

    /// N-12: the session's own DockCards (web `useSessionDock`): THE Queue
    /// and the status banners (#FEED-237: no queued card, a sent message is
    /// the viewer's own bubble). The session view adds
    /// its waiting cards; a root's host (chat, agent channel) adds the
    /// tree's.
    pub(crate) fn session_dock_sources(&self, cx: &App) -> Vec<domain::dock::DockSource> {
        use domain::dock::DockSource;
        // #EXP-1545: a root's Dock shows its picked Live child's Queue.
        let queue_span = tracing::trace_span!("dock.queue").entered();
        let tasks = match &self.queue_from {
            Some((child, name)) => DockSource::Tasks { session_name: Some(name.clone()), queue: child.read(cx).dock_queue() },
            None => DockSource::Tasks { session_name: None, queue: self.dock_queue() },
        };
        // #EXP-1732: a root's suggested tasks with an open item dock first.
        let mut out = if self.tree_scope {
            crate::session_chat::suggestion_sources(&self.tree_suggestions)
        } else {
            Vec::new()
        };
        // #FEED-237 (dock.json): no `queued` source any more: a sent message
        // is the viewer's own bubble at the transcript's bottom.
        out.push(tasks);
        drop(queue_span);
        // #EXP-2443 (waits.json): what this session waits on, the strip
        // resolved live; none (or every one stopped here) = no card.
        if let Some(row) = self.row.as_ref().filter(|row| !row.is_ended()) {
            if let Some(view) = self.waits.view(&row.watching, cx) {
                let domain::dock::DockSource::Watches { watches, .. } = domain::dock::watch_source(&row.watching) else { unreachable!() };
                let watches = watches.into_iter().filter(|watch| !self.waits.stopped.contains(&watch.id)).collect();
                out.push(DockSource::Watches { watches, strip: Some(view.strip) });
            }
        }
        {
            let _span = tracing::trace_span!("dock.banners").entered();
            out.extend(self.dock_banners(cx));
        }
        let _asks_span = tracing::trace_span!("dock.asks").entered();
        // #EXP-2293: the waiting plans and questions (the front one OPEN as
        // THE decision card, the rest folded), oldest first.
        for (at, (row, name)) in self.band_asks().into_iter().enumerate() {
            match row {
                domain::session_tree::SessionChatRow::Plan { id, plan, questions, .. } => out.push(DockSource::Plan {
                    id,
                    text: plan,
                    session_name: name,
                    questions: questions.len(),
                    created_at: at as i64,
                }),
                domain::session_tree::SessionChatRow::Question { id, question, .. } => {
                    out.push(DockSource::Question { id, text: question, session_name: name, created_at: at as i64 })
                }
                _ => {}
            }
        }
        out
    }

    /// #EXP-2443 (waits.json): the watches card's sheet = THE waits view as
    /// ONE genUI document (body + the pinned footer) painted by the IDE's
    /// genUI host like the CI run page; compact rows inside the floating
    /// Assistant widget ([`crate::dock::sheets_contained`]).
    pub(super) fn render_watches_sheet(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> Option<crate::dock::SheetContent> {
        let watching = self.row.as_ref().map(|row| row.watching.clone()).unwrap_or_default();
        let view = self.waits.view(&watching, cx)?;
        let now = crate::session_data::now_ms();
        let options = domain::waits::WaitsSurfaceOptions {
            compact: crate::dock::sheets_contained(),
            times: crate::session_waits::time_titles(&view, now),
            query: self.waits.query.clone(),
        };
        let surface = domain::waits::waits_surface(&view, &options);
        let (body, footer) = if self.may_message {
            (surface.body, surface.footer)
        } else {
            (crate::session_waits::read_only(surface.body), None)
        };
        let mount = |this: &mut Self, part: &str, window: &mut Window, cx: &mut gpui::Context<Self>| {
            let weak = cx.entity().downgrade();
            let on_action: Rc<dyn Fn(eui_gpui::host::ActionEvent, &mut App)> = Rc::new(move |event, cx| {
                let _ = weak.update(cx, |this, cx| this.on_waits_action(event, cx));
            });
            // Its Menus paint above the sheet, also when the floating
            // widget (a popup) holds it.
            let host = Rc::new(crate::ci_run::ActionHost { on_action });
            crate::ci_run::mount_layered(&format!("waits-{part}-{}", this.session_id), host, crate::dock::SHEET_PRIORITY + 1, window, cx)
        };
        if self.waits.body.is_none() {
            self.waits.body = Some(mount(self, "body", window, cx));
        }
        let body_view = self.waits.body.clone()?;
        crate::ci_run::show(&body_view, &mut self.waits.last_body, body, cx);
        let footer = match footer {
            Some(tree) => {
                if self.waits.footer.is_none() {
                    self.waits.footer = Some(mount(self, "footer", window, cx));
                }
                let footer_view = self.waits.footer.clone()?;
                crate::ci_run::show(&footer_view, &mut self.waits.last_footer, tree, cx);
                Some(crate::dock::sheet_footer(footer_view))
            }
            None => None,
        };
        Some(crate::dock::SheetContent {
            meta: Some(SharedString::from(view.total.to_string())),
            action: None,
            body: crate::dock::sheet_body("steer-watches", body_view),
            footer,
        })
    }

    /// #EXP-2443: one event of the waits document (waits.json `events`).
    fn on_waits_action(&mut self, event: eui_gpui::host::ActionEvent, cx: &mut gpui::Context<Self>) {
        let watching = self.row.as_ref().map(|row| row.watching.clone()).unwrap_or_default();
        let view = self.waits.view(&watching, cx);
        match self.waits.on_action(&event, view.as_ref()) {
            crate::session_waits::WaitsAction::Open(id) => {
                if let Some(view) = view.as_ref() {
                    crate::session_waits::open_target(view, &id, cx);
                }
            }
            crate::session_waits::WaitsAction::Stop(ids) => {
                if self.may_message {
                    self.stop_waiting(ids, cx);
                }
            }
            crate::session_waits::WaitsAction::Changed => cx.notify(),
            crate::session_waits::WaitsAction::None => {}
        }
    }

    /// #EXP-2443: Stop waiting, optimistic: the rows leave at once, a
    /// refusal brings them back with the `Couldn't stop waiting` toast.
    fn stop_waiting(&mut self, ids: Vec<String>, cx: &mut gpui::Context<Self>) {
        if ids.is_empty() {
            return;
        }
        self.waits.stopped.extend(ids.iter().cloned());
        cx.notify();
        let (verb, what) = ("stop", "waiting");
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            self.waits.stopped.retain(|id| !ids.contains(id));
            crate::action_error::failed_action(verb, what, None, cx);
            return;
        };
        let session_id = self.session_id.clone();
        cx.spawn(async move |this: gpui::WeakEntity<Self>, cx| {
            let sent = ids.clone();
            let result = cx.background_executor().spawn(async move { api::sessions::unwatch(&trpc, &session_id, &sent) }).await;
            if let Err(err) = result {
                let _ = this.update(cx, |this, cx| {
                    this.waits.stopped.retain(|id| !ids.contains(id));
                    crate::action_error::failed_action_err(verb, what, &err, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// N-12: the sheet of one of [`Self::session_dock_sources`]' cards: THE
    /// Queue's Trace, the queued list with its remove glyphs.
    pub(crate) fn render_session_dock_sheet(
        &mut self,
        row: &domain::dock::DockRow,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> Option<crate::dock::SheetContent> {
        // #EXP-1732: a docked suggested-tasks card = THE suggestions sheet.
        if let Some(domain::session_tree::SessionChatRow::Suggestions { id, start_all, items, .. }) =
            self.tree_suggestions.iter().find(|suggestions| suggestions.id() == row.id).cloned()
        {
            let team_id = self.row.as_ref().and_then(|session| session.team_id.clone());
            return Some(crate::session_chat::suggestions_sheet(&id, start_all, &items, team_id.as_deref(), cx));
        }
        // #EXP-1545: the picked child's Queue opens that child's Trace.
        if row.kind == domain::dock::DockKind::Tasks {
            if let Some((child, _)) = self.queue_from.clone() {
                return child.update(cx, |child, cx| child.render_session_dock_sheet(row, window, cx));
            }
        }
        if row.kind == domain::dock::DockKind::Watches {
            return self.render_watches_sheet(window, cx);
        }
        let body = match row.kind {
            domain::dock::DockKind::Tasks => self.render_task_queue(window, cx)?,
            domain::dock::DockKind::Queued => self.render_queue_strip(cx)?,
            _ => return None,
        };
        Some(crate::dock::SheetContent {
            meta: None,
            action: None,
            body: crate::dock::sheet_body(SharedString::from(format!("steer-dock-sheet-{}", row.id)), body),
            footer: None,
        })
    }

    /// N-12: the banners' action buttons (Reconnect, Switch account).
    /// #PERF-22: only the banners `rows` show get their action: the band
    /// drops an action without its row, and the rate-limit one read the
    /// run registry (a locked file) on every frame of every session.
    pub(crate) fn session_dock_actions(&self, rows: &[domain::dock::DockRow], cx: &mut gpui::Context<Self>) -> Vec<(String, AnyElement)> {
        let shown = |id: &str| rows.iter().any(|row| row.id == id);
        let mut out = Vec::new();
        if matches!(self.phase, ViewerPhase::Reconnecting) && shown("banner:closed") {
            out.push((
                "banner:closed".to_string(),
                Button::new("steer-dock-reconnect")
                    .outline()
                    .small()
                    .cursor_pointer()
                    .icon(Icon::new(registry::UI_REFRESH).xsmall())
                    .label("Reconnect")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.wake("reconnect");
                        cx.notify();
                    }))
                    .into_any_element(),
            ));
        }
        if let Some(switch) = shown("banner:rate-limit").then(|| self.switch_account_control(cx)).flatten() {
            out.push(("banner:rate-limit".to_string(), switch));
        }
        // #EXP-1703: the offline banner's Move = THE device-move picker
        // (`crate::device_move`; a pick = `sessions.send {sessionId,
        // deviceId}`, a refusal = the move-failed toast).
        if let Some(action) = self.row.as_ref().filter(|row| shown("banner:offline") && domain::session_tree::session_offline(row)).and_then(|row| {
            crate::device_move::session_device_move_button(
                "steer-dock-move".into(),
                row,
                self.may_message,
                &domain::session_tree::SESSION_CARD.banner_actions.offline,
                cx,
            )
        }) {
            out.push(("banner:offline".to_string(), action));
        }
        // NEW-53: the Speaking banner's Stop ends the voice.
        if shown("banner:speaking") && etalk_gpui::speak_replies::speaking(cx).is_some_and(|speaking| speaking.shows_in(&self.session_id)) {
            out.push((
                "banner:speaking".to_string(),
                Button::new("steer-dock-stop-speaking")
                    .outline()
                    .small()
                    .cursor_pointer()
                    .icon(Icon::new(registry::UI_STOP).xsmall())
                    .label(etalk::voice::VOICE.copy.stop.clone())
                    .on_click(|_: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        etalk_gpui::speak_replies::stop(cx);
                    })
                    .into_any_element(),
            ));
        }
        // #EXP-1383: the hint's action word sends exactly what the agent
        // menu's New conversation sends (`sessions.send({agentId, text:
        // "/new"})`), a MESSAGE the hosting device's pickup turns into the
        // engine restart; the row stays until the fresh launch re-fetches
        // the brief (the shape update hides it).
        if let Some(agent_id) = shown(&format!("banner:{}", domain::chats::CHATS.agent_hint.banner.id)).then(|| self.agent_hint_agent(cx)).flatten() {
            let hint = &domain::chats::CHATS.agent_hint;
            let line = hint.sends.clone();
            out.push((
                format!("banner:{}", hint.banner.id),
                Button::new("dock-instructions-new")
                    .outline()
                    .small()
                    .cursor_pointer()
                    .label(hint.banner.action.clone())
                    .on_click(move |_: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        crate::chat_actions::send_to_agent(&agent_id, &line, cx);
                    })
                    .into_any_element(),
            ));
        }
        out
    }

    /// N-12: THE Dock of the session view: the session's own cards, then
    /// THE composer; and the open card's sheet. S-3 (dock.json): a waiting
    /// plan / question (the relay's own ask or a tool-posted card) is never a DockCard; it stays inline, answerable.
    pub(super) fn render_session_dock(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> (Option<AnyElement>, Option<AnyElement>) {
        let sources = {
            let _span = tracing::trace_span!("dock.sources").entered();
            self.session_dock_sources(cx)
        };
        let mut rows = domain::dock::dock_rows(&sources);
        let dock = self.dock.clone();
        // #EXP-2293 (decision-card.json): the front ask is THE decision card,
        // OPEN above the composer; every other ask is its FOLDED DockCard.
        let asks = self.band_asks();
        let ask_ids: Vec<&str> = rows
            .iter()
            .filter(|row| matches!(row.kind, domain::dock::DockKind::Plan | domain::dock::DockKind::Question))
            .map(|row| row.id.as_str())
            .collect();
        // #EXP-2974: an ask that lands while the reader is off the tail joins
        // one collected row; nothing they read moves.
        let following = self.chat.near_tail(cx);
        let timed: Vec<(String, i64)> = ask_ids
            .iter()
            .map(|id| (id.to_string(), asks.iter().find(|(ask, _)| ask.id() == *id).and_then(|(ask, _)| ask_created_at(ask, cx)).unwrap_or(i64::MAX)))
            .collect();
        let collected = self.arrivals.settle(&timed, following, window, cx);
        let ask_ids: Vec<&str> = ask_ids.into_iter().filter(|id| !collected.iter().any(|one| one == id)).collect();
        let front = crate::decision_card::open_front(&ask_ids, cx);
        for row in rows.iter_mut() {
            if let Some((ask, name)) = asks.iter().find(|(ask, _)| ask.id() == row.id) {
                crate::decision_card::fold_row(row, ask, name.as_deref(), cx);
            }
        }
        let decision = front.as_deref().and_then(|front| asks.iter().find(|(ask, _)| ask.id() == front)).map(|(ask, name)| {
            let team_id = self.ref_team_id(cx);
            let text = crate::session_chat::ChatText::team(team_id.as_deref()).answering(self.may_message);
            crate::dock::sheet_host(|| crate::decision_card::decision_card(ask, name.as_deref(), &text, self.may_message, &self.images, window, cx))
        });
        rows.retain(|row| front.as_deref() != Some(row.id.as_str()) && !collected.contains(&row.id));
        let held: Vec<&domain::session_tree::SessionChatRow> =
            collected.iter().filter_map(|id| asks.iter().find(|(ask, _)| ask.id() == id).map(|(ask, _)| ask)).collect();
        rows.extend(crate::decision_card::collected_dock_row(&held, cx));
        let viewer = cx.entity().downgrade();
        let review: Rc<dyn Fn(&mut App)> = Rc::new(move |cx: &mut App| {
            let _ = viewer.update(cx, |this, cx| {
                this.arrivals.review(cx);
                cx.notify();
            });
        });
        let on_ask: Rc<dyn Fn(&str, &mut App)> = {
            let review = review.clone();
            Rc::new(move |id: &str, cx: &mut App| match id {
                crate::decision_card::COLLECTED_ROW_ID => review(cx),
                id => crate::decision_card::bring_front(id, cx),
            })
        };
        let sheet = self.render_dock_sheet(&rows, window, cx);
        let mut actions = {
            let _span = tracing::trace_span!("dock.actions").entered();
            self.session_dock_actions(&rows, cx)
        };
        if !held.is_empty() {
            actions.push((
                crate::decision_card::COLLECTED_ROW_ID.to_string(),
                crate::decision_card::collected_review_button(move |cx| review(cx)),
            ));
        }
        let composer = {
            let _span = tracing::trace_span!("dock.composer").entered();
            self.composer_visible().then(|| self.render_composer_card(window, cx)).flatten()
        };
        // #EXP-2370 (weekly-usage.json): THE limit Alert (weekly, or the
        // cloud device's, #EXP-2369) at the composer's top edge, in the
        // band's slot right above it.
        let composer = match (composer, self.limit_alert(cx)) {
            (Some(composer), Some(alert)) => Some(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(domain::dock::DOCK.stack.gap))
                    .child(alert)
                    .child(composer)
                    .into_any_element(),
            ),
            (composer, _) => composer,
        };
        let _span = tracing::trace_span!("dock.band").entered();
        let band = crate::dock::band(
            &dock,
            crate::dock::Band { id: "steer".into(), rows, actions, composer, decision, on_ask: Some(on_ask) },
            window,
            cx,
        );
        (band, sheet)
    }

    /// The open card's sheet (the Queue, the queued list).
    pub(super) fn render_dock_sheet(&mut self, rows: &[domain::dock::DockRow], window: &mut Window, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let open = self.dock.read(cx).sheet_id()?.to_string();
        let Some(row) = rows.iter().find(|row| row.id == open).cloned() else {
            self.dock.update(cx, |state, _| state.close());
            return None;
        };
        // THE sheet is a sheet host: its pickers open inline.
        let content = crate::dock::sheet_host(|| self.render_session_dock_sheet(&row, window, cx))?;
        Some(crate::dock::sheet(&self.dock.clone(), &row, content, window, cx))
    }
}

/// #EXP-2974: when a band ask was made (its message's time, epoch ms).
fn ask_created_at(ask: &domain::session_tree::SessionChatRow, cx: &App) -> Option<i64> {
    use domain::session_tree::SessionChatRow;
    let (SessionChatRow::Plan { id, session_id, .. } | SessionChatRow::Question { id, session_id, .. }) = ask else { return None };
    let messages = crate::session_data::messages_of_session(session_id, cx);
    messages.iter().find(|row| row.id == *id)?.created_at.as_deref().and_then(domain::session_tree::iso_ms)
}
