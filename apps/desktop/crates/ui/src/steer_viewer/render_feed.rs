//! Rendering the feed: the list, the synced and own tails, the narration.

use super::*;

impl SteerSessionView {
    pub(super) fn render_feed(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        // #FEED-260 (SYNCED TAIL): an empty feed whose synced tail holds an
        // agent line is a transcript, never the placeholder.
        // #FEED-327 (steer-enet.json OPEN WAIT): while this install's stored
        // tail is still being read, an empty view draws nothing (no
        // placeholder, no sent inputs, no own tail): never own bubbles alone.
        if self.feed.is_empty() && self.synced_tail.is_empty() && self.open_waits() {
            return div().size_full().into_any_element();
        }
        if self.feed.is_empty() && self.synced_tail.is_empty() {
            // S-3: no paused body; #EXP-1703: the away state below.
            let host_away = self.host_away(cx);
            // #EXP-2000 (steer-enet.json NEVER HELD): a row no device picked
            // up yet (`startedAt` null) says nothing: no copy, spinner or
            // skeleton, only its sent inputs and the own tail at the bottom.
            let never_held = self.phase != ViewerPhase::Live
                && self.row.as_ref().is_some_and(|row| {
                    steer::enet_steer::no_feed_state_held(
                        row.is_ended(),
                        row.busy,
                        host_away,
                        row.started_at.as_deref().is_some_and(|at| !at.is_empty()),
                        false,
                    ) == steer::enet_steer::NoFeedState::Waiting
                });
            // #EXP-2119 (NO FEED): an ended row whose device is ONLINE has no
            // transcript to send: never "offline".
            let online = self.device(cx).online;
            let body: AnyElement = if never_held {
                div().into_any_element()
            } else if self.phase.is_device_offline() && !online {
                // VAPP-171: an ended row no device fed — the machine that
                // holds its transcript, named (×4).
                centered(vec![div()
                    .text_xs()
                    .text_color(muted)
                    .text_center()
                    .child(device_offline_copy(self.device(cx).label.as_deref()))
                    .into_any_element()])
            } else if self.phase != ViewerPhase::Live
                && self.row.as_ref().is_some_and(|row| {
                    steer::enet_steer::no_feed_state_on(row.is_ended(), row.busy, host_away)
                        == steer::enet_steer::NoFeedState::Away
                })
            {
                // #EXP-1703 (steer-enet.json A DEVICE THAT IS AWAY): a live
                // row whose host is offline says so at once (the page
                // EmptyState, no spinner), never "starting"; a cached feed
                // shows as the transcript instead.
                let (title, text) = steer::enet_steer::no_feed_away(self.device(cx).label.as_deref());
                centered(vec![crate::controls::empty_state(
                    Icon::new(registry::UI_DEVICE_OFFLINE),
                    title,
                    Some(SharedString::from(text)),
                    cx,
                )
                .into_any_element()])
            } else if self.phase != ViewerPhase::Live
                && self.row.as_ref().is_some_and(|row| !row.is_ended() && row.is_queued())
            {
                // Android 0.14.134 (steer-enet.json SENT INPUTS): a QUEUED
                // row (sent, its device not on it yet) reads "Starting on
                // {device}" (feedback-states.json), never the idle state.
                let device = self.device(cx).label.filter(|name| !name.is_empty());
                centered(vec![
                    Spinner::new().icon(crate::icons::registry::UI_LOADING).small().into_any_element(),
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(crate::feedback::starting_label(
                            device.as_deref().unwrap_or(steer::enet_steer::NO_FEED_AWAY_DEVICE),
                        ))
                        .into_any_element(),
                ])
            } else if (self.phase == ViewerPhase::Starting || self.phase.is_device_offline())
                && self.row.as_ref().is_some_and(|row| {
                    steer::enet_steer::no_feed_state_held(row.is_ended(), row.busy, host_away, true, online)
                        == steer::enet_steer::NoFeedState::Idle
                })
            {
                // EXP-1487 (`noFeed`): an idle row (waiting for its next
                // message or on an open question) is never "starting"; the
                // viewer keeps redialing underneath.
                centered(vec![
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(steer::enet_steer::NO_FEED_IDLE_TITLE)
                        .into_any_element(),
                    div()
                        .text_xs()
                        .text_color(muted.opacity(0.7))
                        .text_center()
                        .child(steer::enet_steer::NO_FEED_IDLE_TEXT)
                        .into_any_element(),
                ])
            } else if matches!(
                self.phase,
                ViewerPhase::Connecting | ViewerPhase::Starting | ViewerPhase::Reconnecting
            ) {
                centered(vec![
                    Spinner::new().icon(crate::icons::registry::UI_LOADING).small().into_any_element(),
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(if self.phase == ViewerPhase::Starting {
                            "The agent is starting. Waiting for the live stream…"
                        } else {
                            "Connecting…"
                        })
                        .into_any_element(),
                ])
            } else {
                centered(vec![
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("Waiting for activity…")
                        .into_any_element(),
                    div()
                        .text_xs()
                        .text_color(muted.opacity(0.7))
                        .child(
                            "This session isn't publishing an activity feed. It may be marked \
                             private on the desktop, or the desktop app needs an update.",
                        )
                        .into_any_element(),
                ])
            };
            // #EXP-1785 (waiting-cards.json NO FEED): a placeholder has no
            // transcript to hold the cards; the session's WAITING ones draw
            // under it, so a header chip or a Needs-you row reaches a card.
            let waiting: Vec<usize> = self
                .conv_cards
                .iter()
                .enumerate()
                .filter(|(_, row)| {
                    matches!(
                        row,
                        domain::session_tree::SessionChatRow::Plan { decision: None, .. }
                            | domain::session_tree::SessionChatRow::Question { answered: false, .. }
                    )
                })
                .map(|(index, _)| index)
                .collect();
            self.placeholder_deep_link(&waiting, cx);
            // Android 0.14.134 (steer-enet.json SENT INPUTS): what was sent
            // shows at once as the viewer's own bubbles above the copy, the
            // brief a claim consumed included, until the feed lands.
            let inputs = if self.row_ended() { Vec::new() } else { self.render_no_feed_inputs(window, cx) };
            // #FEED-237 (message-delivery.json ORDER): ONE own-bubble
            // mechanism: with no feed the consumed inputs above stand in for
            // the transcript (`read`), then the own tail (the unconsumed rows,
            // the outbox) with their marks, so a fresh send shows at once.
            self.refresh_own_tail(true, cx);
            // #EXP-1975 (find-in-chat.json): with no document the sent
            // inputs and the own tail are find in chat's rows; the stops are
            // counted here (the document's push does it otherwise).
            let _ = self.find_frame(cx);
            // #FEED-239: the tail continues the inputs' own group.
            let lead = inputs.is_empty();
            let own: Vec<AnyElement> = self
                .own_tail
                .clone()
                .iter()
                .enumerate()
                .map(|(index, bubble)| {
                    let row_id = ORPHAN_ROW_BASE.saturating_sub(512).saturating_add(index as FeedItemId);
                    let avatar = if index == 0 { lead } else { self.own_tail_avatar(index) };
                    self.render_own_bubble(row_id, bubble, avatar, window, cx)
                })
                .collect();
            // #EXP-1998 (find-in-chat.json): ONE scrolling column (the sent
            // inputs, then the own tail), so find in chat centres a bubble
            // (by its index here) when they outgrow the pane.
            let inputs = (!inputs.is_empty() || !own.is_empty()).then(|| {
                v_flex()
                    .id("steer-no-feed-rows")
                    .w_full()
                    .flex_shrink(1.)
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.no_feed_scroll)
                    .px_4()
                    .when(!lead, |column| column.pt_2())
                    .gap_2()
                    .children(inputs)
                    .children(own)
                    .into_any_element()
            });
            if waiting.is_empty() && inputs.is_none() {
                return div().flex_1().min_h_0().child(body).into_any_element();
            }
            let cards = (!waiting.is_empty()).then(|| self.render_conversation_cards(&waiting, window, cx));
            return v_flex()
                .flex_1()
                .min_h_0()
                // #EXP-2000: nothing to say yet, the own bubbles at the bottom.
                .when(never_held, |column| column.child(div().flex_1()))
                .children(inputs)
                // #EXP-1998: the copy keeps its room under a long column.
                .when(!never_held, |column| column.child(div().flex_1().min_h(px(160.)).child(body)))
                .children(cards.map(|cards| div().w_full().flex_shrink_0().px_4().pb_2().child(cards)))
                .into_any_element();
        }

        // #EXP-1886: the FEED's rows only (a synced tail alone is not the
        // replay), under this view's own session.
        if !self.feed.is_empty() {
            crate::dev_ready::note_feed_painted(&self.session_id);
        }
        // #EDE-65 lane O: the transcript IS the shared chat document (its
        // windowed list, its bubbles), the rows it does not draw painted by
        // this view ([`Self::chat_host_row`]); [`Self::sync_list`] ran at the
        // top of this frame. EXP-787: the list spans the pane (its scrollbar
        // at the pane's edge), each row in the reading column.
        let before = self.sync_chat(window, cx);
        self.chat
            .element(before, cx.entity_id())
            .unwrap_or_else(|| div().flex_1().min_h_0().into_any_element())
    }

    /// Android 0.14.134 (steer-enet.json SENT INPUTS): the session's
    /// consumed person inputs ([`no_feed_inputs`]) as the transcript's own
    /// message bubbles, oldest first; `None` when there are none.
    /// The consumed person inputs a placeholder shows (`id`, text, `HH:mm`),
    /// oldest first: what [`Self::render_no_feed_inputs`] draws and find
    /// in chat counts (#EXP-1975).
    pub(crate) fn no_feed_input_rows(&self, cx: &App) -> Vec<(String, String, String)> {
        self.no_feed_inputs_authored(cx).into_iter().map(|(id, text, time, _)| (id, text, time)).collect()
    }

    /// [`Self::no_feed_input_rows`] with each input's author
    /// (`messages.author_id`, #EXP-1990).
    pub(super) fn no_feed_inputs_authored(&self, cx: &App) -> Vec<(String, String, String, Option<String>)> {
        let messages = crate::session_data::messages_of_session(&self.session_id, cx);
        // #EXP-1998: the newest `NO_FEED_INPUTS_MAX`, or every one from the
        // message find in chat landed on.
        let all = no_feed_inputs(&messages, usize::MAX);
        let ids: Vec<&str> = all.iter().map(|message| message.id.as_str()).collect();
        let skip = chat_find::widened_skip(&ids, steer::enet_steer::NO_FEED_INPUTS_MAX, self.find_widen.as_deref());
        all.into_iter()
            .skip(skip)
            .filter_map(|message| {
                let text = match message.locked() {
                    Some(reason) => domain::sealed::PLACEHOLDER.text(reason).to_string(),
                    None => message.body_text().to_string(),
                };
                // #FEED-237: the time the bubble wears (message-delivery.json).
                let time = crate::session_chat::clock(message.created_at.as_deref());
                (!domain::transcript_grouping::is_blank_text(&text))
                    .then(|| (message.id.clone(), text, time, message.author_id.clone().filter(|id| !id.is_empty())))
            })
            .collect()
    }

    /// #EXP-1990 (transcript-grouping.json): the SENT INPUTS' grouping: the
    /// viewer's own on the right, a teammate's on the left under their
    /// avatar and name (a shared chat, a team agent's group chat).
    pub(super) fn no_feed_layouts(
        &self,
        inputs: &[(String, String, String, Option<String>)],
        cx: &App,
    ) -> Vec<domain::transcript_grouping::TranscriptRowLayout> {
        use domain::transcript_grouping::{transcript_layout, TranscriptChat, TranscriptInput, TranscriptItem, TranscriptMember};
        let viewer = crate::queries::active_account(cx).map(|account| account.user_id).filter(|id| !id.is_empty());
        let users = sync::Store::try_global(cx).map(|store| store.collections().users.clone());
        let mut ids: Vec<&str> = inputs.iter().filter_map(|(_, _, _, author)| author.as_deref()).collect();
        ids.sort_unstable();
        ids.dedup();
        let members = ids
            .into_iter()
            .map(|id| {
                let user = users.as_ref().and_then(|users| users.read(cx).get(id).cloned());
                TranscriptMember { id: id.to_string(), name: crate::comments::user_label(id, user.as_ref()) }
            })
            .collect();
        transcript_layout(&TranscriptInput {
            viewer_id: viewer.clone(),
            members,
            chat: TranscriptChat {
                session_id: self.session_id.clone(),
                agent_id: self.row.as_ref().and_then(|row| row.agent_id.clone()).filter(|id| !id.is_empty()),
                ..TranscriptChat::default()
            },
            items: inputs
                .iter()
                .map(|(id, _, _, author)| {
                    TranscriptItem::message(
                        id.clone(),
                        domain::contract::MESSAGE_AUTHOR_KIND_USER,
                        author.as_deref().or(viewer.as_deref()),
                        None,
                    )
                })
                .collect(),
            ..TranscriptInput::default()
        })
    }

    /// #EXP-1998: one element per bubble (the placeholder's scrolling
    /// column holds them with the own tail, find in chat centres by index).
    pub(super) fn render_no_feed_inputs(&self, window: &mut Window, cx: &mut gpui::Context<Self>) -> Vec<AnyElement> {
        let inputs = self.no_feed_inputs_authored(cx);
        let layouts = self.no_feed_layouts(&inputs, cx);
        let count = inputs.len() as FeedItemId;
        let mut column = Vec::with_capacity(inputs.len());
        for (index, (id, text, time, _)) in inputs.into_iter().enumerate() {
            let layout = layouts.get(index);
            let own = layout.is_none_or(|layout| layout.side == domain::transcript_grouping::TranscriptSide::Own);
            // A synthetic item id just below the synthetic rows' (the feed
            // is empty while these show).
            let item = ORPHAN_ROW_BASE - count + index as FeedItemId;
            let sizes = crate::session_chat::transcript_sizes();
            let name = layout.filter(|layout| !own && layout.name).and_then(|layout| layout.sender.as_ref()).map(|sender| sender.display_name());
            let width = self.user_bubble_width(&text, name.as_deref(), sizes.avatar + sizes.avatar_gap, own, window);
            let bubble = crate::session_chat::message_bubble(
                crate::session_chat::MessageBubble {
                    id: SharedString::from(format!("steer-sent-input-{id}")),
                    body: self.render_user_message(item, &text, Some(&domain::find_in_chat::message_key(&id)), cx),
                    time,
                    own,
                    name,
                    link: None,
                    // #FEED-237: a consumed input = processed into the
                    // session (message-delivery.json `read`); the
                    // unconsumed ones and the outbox follow as the own tail.
                    status: own.then_some(domain::message_delivery::DeliveryState::Read),
                    menu: None,
                    width: Some(width),
                    tail: layout.map_or(index == 0, |layout| layout.tail).into(),
                },
                cx,
            );
            // #FEED-239: an own group wears the viewer's avatar on its
            // first; #EXP-1990: a teammate's group theirs.
            column.push(match layout {
                Some(layout) => crate::session_chat::sender_row(Some(layout), bubble, cx),
                None => crate::session_chat::own_row(index == 0, bubble, cx).into_any_element(),
            });
        }
        column
    }

    /// EXP-1228 — the transcript's right-click menu: the composer's own
    /// native menu (gpui-component `Textarea` ships Cut · Copy · Paste ·
    /// Select All), reduced to the one row a read-only transcript can take.
    /// Copy is disabled without a selection. It copies what ⌘C copies over
    /// the transcript (gpui-component `Root`'s copy: the window text
    /// selection), read NOW and carried by [`CopyTranscriptSelection`]
    /// (EXP-1266) — a focused composer's own Copy would swallow the keyboard
    /// action, so the row is an action of its own.
    pub(super) fn on_feed_context_menu(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        open_transcript_menu(event.position, window, cx);
    }

    /// EXP-787 — the rhythm class of list row `ix`: the feed row's own class,
    /// or [`RowClass::Tool`] for the synthetic "Working…" line past the last
    /// spec (it is machine chatter like the calls it trails).
    pub(super) fn row_class(&self, ix: usize) -> RowClass {
        match self.rows.get(ix) {
            Some(spec) => spec.class(self.feed.items()),
            // #FEED-260: the synced tail's agent lines are prose, its
            // inputs a sent message.
            None => match ix.checked_sub(self.rows.len()).and_then(|index| self.synced_tail.get(index)) {
                Some(row) if row.agent => RowClass::Prose,
                Some(_) => RowClass::Turn,
                None => RowClass::Tool,
            },
        }
    }

    /// EXP-787 — the space ABOVE list row `ix`: the shared ladder
    /// ([`transcript_gap`]) over its predecessor's class, mapped onto the
    /// design tokens. The FIRST painted row takes none.
    pub(super) fn row_gap(&self, ix: usize) -> Pixels {
        let Some(prev) = ix.checked_sub(1) else {
            return px(0.);
        };
        // #EXP-1736: between two message bubbles, the grouping's gap (3 in
        // a group, 12 between); the ladder everywhere else.
        let message = |ix: usize| {
            self.transcript
                .get(ix)
                .is_some_and(|(kind, _)| *kind == domain::transcript_grouping::TranscriptItemKind::Message)
        };
        if message(prev) && message(ix) {
            if let Some(layout) = self.row_layout(ix) {
                return px(layout.gap);
            }
        }
        px(match transcript_gap(self.row_class(prev), self.row_class(ix)) {
            Gap::Turn => transcript::GAP_TURN,
            Gap::Block => transcript::GAP_BLOCK,
            Gap::Tool => transcript::GAP_TOOL,
            Gap::Default => transcript::GAP_DEFAULT,
        })
    }

    /// #EDE-65 lane O: list row `ix` as the Chat tab's document paints it
    /// (a host row): EXP-787's ladder gap above the row's content; the
    /// document's row is the reading column (EXP-927's [`work_column_row`]).
    pub(crate) fn chat_host_row(&mut self, ix: usize, window: &mut Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        // #LOGS-10: under the head cards, the first row keeps the gap it
        // had below them inside its own row.
        let gap = if ix == 0 && !self.conv_head().is_empty() { px(transcript::GAP_BLOCK) } else { self.row_gap(ix) };
        let element = self.render_list_row(ix, window, cx);
        // Tests find the row the document painted by its row key.
        let key = self.row_keys.get(ix).map(|key| crate::chat_tab_transcript::row_key(key.id)).unwrap_or_default();
        div()
            .w_full()
            .min_w_0()
            .pt(gap)
            .debug_selector(move || format!("chat-host-row.{key}"))
            .child(element)
            .into_any_element()
    }

    /// #LOGS-10: head card `index` as the Chat tab's document paints it, a
    /// row of its own above the first list row (the first of them flush,
    /// the rest a block gap apart, as they stacked inside that row).
    pub(crate) fn chat_card_row(&mut self, index: usize, window: &mut Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let gap = if self.conv_head().first() == Some(&index) { px(0.) } else { px(transcript::GAP_BLOCK) };
        div().w_full().min_w_0().pt(gap).child(self.render_conversation_cards(&[index], window, cx)).into_any_element()
    }

    /// EXP-783 (#EDE-65 lane O: the document's paging row painted): the
    /// reader reached the top of the window; pull the next page of the run
    /// in behind it. The transcript keeps the reader's first row in place
    /// across the front splice, so this fires again only if the reader keeps
    /// scrolling up, and not at all once the whole run is in.
    pub(crate) fn chat_page_painted(&mut self, cx: &mut gpui::Context<Self>) {
        if !self.extend_window && self.can_grow_window() {
            self.extend_window = true;
            cx.notify();
        }
    }

    /// #FEED-237 (message-delivery.json): the viewer's own synced rows the
    /// device has not consumed, then the outbox's kept entries (a synced
    /// row took the place of the ones `outboxMerge` drops). The main
    /// transcript only; re-read when the rows or the outbox moved.
    pub(super) fn refresh_own_tail(&mut self, main: bool, cx: &mut gpui::Context<Self>) {
        let viewer = crate::queries::active_account(cx).map(|account| account.user_id);
        let (true, Some(viewer)) = (main, viewer) else {
            self.own_tail.clear();
            self.own_tail_key = None;
            self.own_tail_expiry = None;
            self.own_tail_timer = None;
            return;
        };
        let rows = crate::session_data::messages_of_session(&self.session_id, cx);
        let now_ms = chrono::Utc::now().timestamp_millis();
        let key = (
            Rc::as_ptr(&rows) as usize,
            crate::session_outbox::revision(cx),
            Some(viewer.clone()),
            self.feed_epoch,
            self.feed.generation(),
        );
        let expired = self.own_tail_expiry.is_some_and(|expiry| now_ms >= expiry);
        if self.own_tail_key.as_ref() == Some(&key) && !expired {
            return;
        }
        let kept = crate::session_outbox::reconcile(&self.session_id, &viewer, &rows, cx);
        // HANDOFF (message-delivery.json `handoffCases`): a consumed own row
        // keeps its bubble until the transcript's main-lane person row that
        // echoes it appears; with no feed SENT INPUTS draws it instead.
        // (Only read the feed when a row could be held: a streaming turn
        // moves the feed's generation every frame.)
        let feed_empty = self.feed.is_empty();
        let may_hold = !feed_empty && crate::session_outbox::may_hold(&viewer, now_ms, &rows);
        let pending = !feed_empty && rows.iter().any(|row| row.is_from_user() && row.is_queued());
        let echoes: Vec<domain::message_delivery::HandoffEcho> = (may_hold || pending)
            .then(|| self.feed.items())
            .into_iter()
            .flatten()
            .filter_map(|item| match &item.kind {
                FeedKind::UserMessage { text, subagent_id: None, at } => {
                    Some(domain::message_delivery::HandoffEcho { text: text.clone(), at: *at })
                }
                _ => None,
            })
            .collect();
        let (held, expiry) =
            crate::session_outbox::held_rows(&viewer, now_ms, feed_empty, &rows, &echoes);
        self.own_tail = crate::session_outbox::own_tail(&viewer, &rows, &held, &kept);
        // #EXP-2119: a row the transcript echoes already is not drawn twice.
        if pending {
            let echoed = crate::session_outbox::echoed_pending(&rows, &echoes);
            self.own_tail.retain(|bubble| bubble.message_id.as_ref().is_none_or(|id| !echoed.contains(id)));
        }
        // The reconcile may have dropped entries (a new revision).
        self.own_tail_key = Some((key.0, crate::session_outbox::revision(cx), key.2, key.3, key.4));
        if expiry != self.own_tail_expiry {
            self.own_tail_expiry = expiry;
            // One timer at the newest held row's consumedAt + handoffMaxMs.
            self.own_tail_timer = expiry.map(|expiry| {
                let wait = std::time::Duration::from_millis(expiry.saturating_sub(now_ms).max(0) as u64 + 50);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
            });
        }
    }

    /// #FEED-260 (steer-enet.json SYNCED TAIL): while the feed is not live,
    /// the session's synced messages after its last row (their bodies
    /// opened as every synced message is); none while live, none on a
    /// subagent's tab. Re-read when the rows or the feed moved.
    pub(super) fn refresh_synced_tail(&mut self, main: bool, cx: &mut gpui::Context<Self>) {
        // #FEED-327 (steer-enet.json TAIL LIVE): a remote feed turns live at
        // its join's `activity_reset`, but until that replay COMMITS the
        // visible feed is still the painted tail, which keeps its synced tail.
        let committed = self.replayed || !matches!(self.source, FeedSource::Remote { .. });
        let live = steer::enet_steer::tail_live(self.phase == ViewerPhase::Live, committed);
        if !main || live {
            self.synced_tail.clear();
            self.synced_tail_all.clear();
            self.synced_tail_key = None;
            return;
        }
        let rows = crate::session_data::messages_of_session(&self.session_id, cx);
        // An empty feed takes the tail only while its live transcript cannot
        // be loaded (#EXP-2138: the last dial said NO FEED, whatever the row).
        let no_feed = self.phase == ViewerPhase::Starting || self.phase.is_device_offline();
        let unreachable = steer::enet_steer::tail_unreachable(self.row_ended(), no_feed, self.host_away(cx));
        let key = (Rc::as_ptr(&rows) as usize, self.feed_epoch, self.feed.generation(), unreachable);
        if self.synced_tail_key == Some(key) {
            return;
        }
        // #EXP-1998: every drawable one (find in chat counts them), then the
        // newest `SYNCED_TAIL_MAX` or every one from find's landing on.
        let mut all = synced_tail_rows(live, unreachable, self.feed.items(), &rows);
        self.synced_tail_all = all.iter().map(|row| row.id.clone()).collect();
        let ids: Vec<&str> = self.synced_tail_all.iter().map(String::as_str).collect();
        let skip = chat_find::widened_skip(&ids, steer::enet_steer::SYNCED_TAIL_MAX, self.find_widen.as_deref());
        self.synced_tail = all.split_off(skip);
        self.synced_tail_key = Some(key);
    }

    /// #FEED-260 (steer-enet.json OFFLINE LINE): the `noFeedAway.title`
    /// THE inline marker ends a not-live transcript with, when its live
    /// transcript cannot be loaded (an ended row whose dial said NO FEED,
    /// a row not ended whose device is offline); `None` otherwise.
    pub(super) fn offline_line_label(&self, main: bool, cx: &App) -> Option<String> {
        let shown = self.rows.len() + self.synced_tail.len();
        let line = steer::enet_steer::offline_line(
            self.phase == ViewerPhase::Live,
            shown,
            self.row_ended(),
            self.phase.is_device_offline(),
            self.host_away(cx),
            self.device(cx).online,
        );
        (main && line).then(|| steer::enet_steer::no_feed_away(self.device(cx).label.as_deref()).0)
    }

    /// #FEED-260: synced tail row `index` (list row `ix`): the agent's
    /// narration bubble under its sender, or an own bubble (a consumed
    /// input reads `read`), each with its `HH:mm`.
    pub(super) fn render_synced_tail_row(&self, ix: usize, index: usize, window: &Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let Some(row) = self.synced_tail.get(index).cloned() else {
            return div().into_any_element();
        };
        let row_id = synthetic_row_id(index).unwrap_or(ORPHAN_ROW_BASE);
        let layout = self.row_layout(ix).cloned();
        if row.agent {
            let key = domain::find_in_chat::message_key(&row.id);
            let express = NarrationRow {
                row_key: domain::chat_express::synced_row_key(&row.id),
                message_id: Some(row.id.clone()),
                is_final: true,
            };
            let element = self.render_narration(row_id, row.text, row.at, false, Some(&key), express, window, cx);
            return crate::session_chat::sender_row(layout.as_ref(), element, cx);
        }
        // #EXP-2071: a press = its author's bubble with its body, else THE
        // inline marker; #EXP-2075: a teammate's marker names them (a full
        // row carries no sender: their synced name, as the grouping's
        // members), the viewer's own reads `you`.
        let row = match domain::chat_express::parse_action_input(&row.text) {
            Some((card, body)) if body.trim().is_empty() => {
                let viewer = crate::queries::active_account(cx).map(|account| account.user_id).filter(|id| !id.is_empty());
                let author = row.author_id.as_deref().filter(|id| viewer.as_deref() != Some(*id)).map(|id| {
                    let user = sync::Store::try_global(cx).and_then(|store| store.collections().users.read(cx).get(id).cloned());
                    crate::comments::user_label(id, user.as_ref())
                });
                let label = domain::chat_express::action_marker(&card.name, author.as_deref());
                return crate::surface_card::transcript_marker(SharedString::from(format!("steer-action-{}", row.id)), &label, None, cx);
            }
            Some((_, body)) => SyncedTailRow { text: body, ..row },
            None => row,
        };
        let avatar = layout.as_ref().is_none_or(|layout| layout.avatar);
        // #EXP-1990: a teammate's input is theirs (left, their avatar and
        // name), never the viewer's.
        let own = layout.as_ref().is_none_or(|layout| layout.side == domain::transcript_grouping::TranscriptSide::Own);
        let sizes = crate::session_chat::transcript_sizes();
        let name = layout.as_ref().filter(|layout| !own && layout.name).and_then(|layout| layout.sender.as_ref()).map(|sender| sender.display_name());
        let width = self.user_bubble_width(&row.text, name.as_deref(), sizes.avatar + sizes.avatar_gap, own, window);
        let bubble = crate::session_chat::message_bubble(
            crate::session_chat::MessageBubble {
                id: SharedString::from(format!("steer-synced-tail-{}", row.id)),
                body: self.render_user_message(row_id, &row.text, Some(&domain::find_in_chat::message_key(&row.id)), cx),
                time: row.at.map(crate::session_chat::clock_ms).unwrap_or_default(),
                own,
                name,
                link: None,
                // A consumed input = processed into the session
                // (message-delivery.json `read`).
                status: own.then_some(domain::message_delivery::DeliveryState::Read),
                menu: None,
                width: Some(width),
                tail: layout.as_ref().is_none_or(|layout| layout.tail).into(),
            },
            cx,
        );
        if !own {
            return crate::session_chat::sender_row(layout.as_ref(), bubble, cx);
        }
        crate::session_chat::own_row(avatar, bubble, cx)
    }

    /// #FEED-237: one own bubble (the viewer's, right) with its delivery
    /// mark beside its `HH:mm` and its menu (`bubbleActions`); #FEED-239:
    /// left of the viewer's avatar (`avatar` = the own group's first row).
    pub(super) fn render_own_bubble(
        &self,
        row_id: FeedItemId,
        bubble: &crate::session_outbox::OwnBubble,
        avatar: bool,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        use domain::message_delivery::{bubble_actions, BubbleAction};
        let sizes = crate::session_chat::transcript_sizes();
        // #EXP-2089: a teammate's not-consumed row = THEIR bubble (left,
        // their avatar and name, its time, no mark, no menu).
        if bubble.member_id.is_some() {
            let layout = self.own_tail_layout(&bubble.key, cx);
            let name = layout.as_ref().filter(|layout| layout.name).and_then(|layout| layout.sender.as_ref()).map(|sender| sender.display_name());
            let width = self.user_bubble_width(&bubble.text, name.as_deref(), sizes.avatar + sizes.avatar_gap, false, window);
            let at = domain::instant::parse_instant(&bubble.created_at);
            let element = crate::session_chat::message_bubble(
                crate::session_chat::MessageBubble {
                    id: SharedString::from(format!("steer-member-bubble-{}", bubble.key)),
                    body: self.render_user_message(row_id, &bubble.text, Some(&chat_find::own_bubble_key(bubble)), cx),
                    time: at.map(crate::session_chat::clock_ms).unwrap_or_default(),
                    own: false,
                    name,
                    link: None,
                    status: None,
                    menu: None,
                    width: Some(width),
                    tail: layout.as_ref().is_none_or(|layout| layout.tail).into(),
                },
                cx,
            );
            return crate::session_chat::sender_row(layout.as_ref(), element, cx);
        }
        let width = self.user_bubble_width(&bubble.text, None, sizes.avatar + sizes.avatar_gap, true, window);
        let session_id = self.session_id.clone();
        let target = bubble.clone();
        let actions = if self.may_message { bubble_actions(bubble.state, bubble.stored) } else { Vec::new() };
        let menu = (!actions.is_empty()).then(|| crate::session_chat::BubbleMenu {
            actions,
            on_pick: Rc::new(move |action: BubbleAction, _: &mut Window, cx: &mut App| match (action, target.client_id.as_deref()) {
                (BubbleAction::Retry, Some(client_id)) => crate::session_outbox::retry(&session_id, client_id, cx),
                (BubbleAction::Delete, Some(client_id)) => crate::session_outbox::delete(&session_id, client_id, cx),
                (BubbleAction::Cancel, _) => crate::session_outbox::cancel(&session_id, &target, cx),
                _ => {}
            }),
        });
        let at = domain::instant::parse_instant(&bubble.created_at);
        let element = crate::session_chat::message_bubble(
            crate::session_chat::MessageBubble {
                id: SharedString::from(format!("steer-own-bubble-{}", bubble.key)),
                body: self.render_user_message(row_id, &bubble.text, Some(&chat_find::own_bubble_key(bubble)), cx),
                time: at.map(crate::session_chat::clock_ms).unwrap_or_default(),
                own: true,
                name: None,
                link: None,
                status: Some(bubble.state),
                menu,
                width: Some(width),
                tail: avatar.into(),
            },
            cx,
        );
        crate::session_chat::own_row(avatar, element, cx)
    }

    /// #EXP-2089: the grouping of the tail's bubble `key` (a teammate's row
    /// sits under their avatar and name, a group's first only), through THE
    /// grouping the SENT INPUTS use.
    pub(super) fn own_tail_layout(&self, key: &str, cx: &App) -> Option<domain::transcript_grouping::TranscriptRowLayout> {
        let inputs: Vec<(String, String, String, Option<String>)> = self
            .own_tail
            .iter()
            .map(|bubble| (bubble.key.clone(), String::new(), String::new(), bubble.member_id.clone()))
            .collect();
        let at = inputs.iter().position(|(id, ..)| id == key)?;
        self.no_feed_layouts(&inputs, cx).into_iter().nth(at)
    }

    /// #FEED-239: whether own-tail bubble `index` starts the own group (the
    /// viewer's avatar): the first one, unless the transcript's last row
    /// right above it is the viewer's own.
    pub(super) fn own_tail_avatar(&self, index: usize) -> bool {
        if index > 0 {
            // #EXP-2089: an own bubble right after a teammate's opens the
            // own group again.
            return self.own_tail.get(index - 1).is_some_and(|before| before.member_id.is_some());
        }
        let between = !self.orphan_workflows.is_empty() || !self.conv_tail().is_empty();
        // #FEED-260: the synced tail's last row, when there is one.
        let last_own = (self.rows.len() + self.synced_tail.len())
            .checked_sub(1)
            .and_then(|ix| self.row_layout(ix))
            .is_some_and(|layout| layout.side == domain::transcript_grouping::TranscriptSide::Own);
        between || !last_own
    }

    /// One transcript row by list index: the cached spec resolved against
    /// the feed and rendered exactly as before, or — past the last spec —
    /// the synthetic "Working…" line. EXP-787: the row's own vertical padding
    /// is gone; [`Self::chat_host_row`] gives it the gap the ladder chose
    /// from the row before it.
    pub(super) fn render_list_row(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let Some(spec) = self.rows.get(ix) else {
            // §3: past the transcript sit the orphan workflow cards, then the
            // synthetic "Working…" line.
            let past = ix - self.rows.len();
            // #FEED-260: the synced tail first, right after the feed.
            if past < self.synced_tail.len() {
                return self.render_synced_tail_row(ix, past, window, cx);
            }
            let synced = self.synced_tail.len();
            let orphan = past
                .checked_sub(synced)
                .and_then(|o| self.orphan_workflows.get(o))
                .and_then(|id| self.feed.workflow_for(id))
                .cloned();
            if let Some(workflow) = orphan {
                return self.render_workflow_card(&workflow, None, cx);
            }
            // Session 58cb32df: the unanchored conversation cards.
            let conv_tail = self.conv_tail();
            let at = past.checked_sub(synced + self.orphan_workflows.len());
            let tail = at.and_then(|t| conv_tail.get(t).copied());
            if let Some(card) = tail {
                return self.render_conversation_cards(&[card], window, cx);
            }
            // #FEED-237: then the viewer's own bubbles.
            let own = at.and_then(|t| t.checked_sub(conv_tail.len()));
            if let Some(bubble) = own.and_then(|o| self.own_tail.get(o).cloned()) {
                let row_id = synthetic_row_id(past).unwrap_or(ORPHAN_ROW_BASE);
                let avatar = own.is_some_and(|o| self.own_tail_avatar(o));
                return self.render_own_bubble(row_id, &bubble, avatar, window, cx);
            }
            // #FEED-260 (OFFLINE LINE): THE inline marker, the `Context
            // compacted` row's, reading `noFeedAway.title`.
            let line = own.and_then(|o| o.checked_sub(self.own_tail.len())) == Some(0);
            if let Some(label) = self.offline_line.as_ref().filter(|_| line) {
                return crate::surface_card::transcript_marker(
                    SharedString::from(format!("steer-offline-line-{}", self.session_id)),
                    label,
                    None,
                    cx,
                );
            }
            return self.render_working_row(cx);
        };
        let live = self.phase == ViewerPhase::Live;
        let last_row = self.rows.len().saturating_sub(1);
        let spec = spec.clone();
        let row = spec.resolve(self.feed.items());
        let element = self.render_row(&row, ix == last_row && live, &self.active, window, cx);
        // #EXP-1736: anyone else's row sits under its sender's avatar (the
        // conversation cards beside it stay full width).
        let layout = self.row_layout(ix).cloned();
        let element = crate::session_chat::sender_row(layout.as_ref(), element, cx);
        // Session 58cb32df: the conversation cards the row's calls posted.
        let anchored: Vec<usize> = spec
            .item_indices()
            .iter()
            .filter_map(|&index| self.feed.items().get(index))
            .filter_map(|item| self.conv_anchors.get(&item.id))
            .flatten()
            .copied()
            .collect();
        // (#LOGS-10: the unanchored ones above the first row are rows of
        // their own, [`Self::chat_card_row`].)
        let element = if anchored.is_empty() {
            element
        } else {
            v_flex()
                .w_full()
                .min_w_0()
                .gap(px(transcript::GAP_BLOCK))
                .child(element)
                .when(!anchored.is_empty(), |column| column.child(self.render_conversation_cards(&anchored, window, cx)))
                .into_any_element()
        };
        element
    }

    pub(super) fn render_row(
        &self,
        row: &FeedRow<'_>,
        live_tail: bool,
        active: &HashSet<FeedItemId>,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        match row {
            FeedRow::Single(item) => self.render_item(item, active, window, cx),
            // EXP-850 §3: a `Workflow` call never reaches a tool RUN — the
            // grouping keeps it a row of its own (`is_workflow_call`), which
            // renders as the card.
            FeedRow::ToolRun { id, items } => self.render_tool_run(*id, items, live_tail, window, cx),
            // EXP-916: a run of edits is the ONE edited-files card.
            FeedRow::Edits { id, items } => self.render_edits_card(*id, items, cx),
            // EXP-948: a run of the SAME Exponential tool is its own captioned
            // row — our work is never folded away as "N other tools".
            FeedRow::ExpRun { id, items } => self.render_exp_tool_run(*id, items, live_tail, window, cx),
            FeedRow::Ask { id, items, .. } => self.render_ask(*id, items, active, window, cx),
            FeedRow::Subagent { id, items, .. } => self.render_subagent(*id, items, window, cx),
        }
    }

    /// The agent's prose: its mark beside the chat-rhythm markdown.
    /// #VAPP-258: `streaming` = the live run's last item (the reply being
    /// written: genUI holds its unfinished tail back).
    /// #EXP-1736: THE bubble under the session's (or its agent's) avatar,
    /// its name over a group's first bubble.
    pub(super) fn render_narration(
        &self,
        id: FeedItemId,
        text: String,
        at: Option<i64>,
        streaming: bool,
        find_key: Option<&str>,
        express: NarrationRow,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        // #EXP-1772: a blank agent turn draws nothing (no empty bubble).
        if domain::transcript_grouping::is_blank_text(&text) {
            return div().into_any_element();
        }
        let layout = self.item_layout(id).cloned();
        let mark = find_key.and_then(|key| self.find_mark(key));
        // #EXP-2071 (chat-express.json DRAW): a row with Express blocks =
        // its prose bubbles and its block frames, ONE sender group.
        let segments = crate::express_view::split(&express.row_key, &text, express.is_final, cx);
        let Some(segments) = segments else {
            return self.narration_bubble(SharedString::from(format!("{id}")), text, at, streaming, mark, layout.as_ref(), cx);
        };
        let marks = crate::express_view::segment_marks(&segments, mark.as_ref());
        let target = crate::express_view::ExpressTarget {
            session_id: self.session_id.clone(),
            message_id: express.message_id,
            row_key: express.row_key,
            actions: true,
        };
        let count = segments.len();
        let mut prose = |index: usize, text: &str, first: bool, last_prose: bool, cx: &mut App| {
            // The name, avatar and tail on the row's first segment only; the
            // `HH:mm` on its LAST prose bubble.
            let layout = layout.clone().map(|mut layout| {
                if !first {
                    layout.name = false;
                    layout.tail = false;
                }
                layout
            });
            self.narration_bubble(
                SharedString::from(format!("{id}-{index}")),
                text.to_string(),
                at.filter(|_| last_prose),
                streaming && index + 1 == count,
                marks.get(index).cloned().flatten(),
                layout.as_ref(),
                cx,
            )
        };
        crate::express_view::row_column(&format!("steer-{id}"), &segments, &target, &mut prose, window, cx)
    }

    /// THE agent bubble of one prose run (`key` suffixes its ids).
    pub(super) fn narration_bubble(
        &self,
        key: SharedString,
        text: String,
        at: Option<i64>,
        streaming: bool,
        mark: Option<serde_json::Value>,
        layout: Option<&domain::transcript_grouping::TranscriptRowLayout>,
        cx: &mut App,
    ) -> AnyElement {
        // #EXP-1888: the whole reply, never folded.
        let view = self.with_issue_chips(
            self.prose(SharedString::from(format!("steer-narration-{key}")), text)
                .streaming(streaming)
                // #EXP-1975: a narration the IDE draws (cards beside it, the
                // synced tail's host rows) paints find in chat's marks too.
                .highlight(mark),
            cx,
        );
        let body = div().w_full().min_w_0().child(body_text(div()).min_w_0().child(view)).into_any_element();
        crate::session_chat::message_bubble(
            crate::session_chat::MessageBubble {
                id: SharedString::from(format!("steer-bubble-{key}")),
                body,
                // #EXP-1864: every bubble wears its `HH:mm` (the first
                // fragment's `at`).
                time: at.map(crate::session_chat::clock_ms).unwrap_or_default(),
                own: false,
                name: layout.filter(|layout| layout.name).and_then(|layout| layout.sender.as_ref()).map(|sender| sender.display_name()),
                link: layout.and_then(|layout| layout.sender.as_ref()).and_then(|sender| sender.link.clone()),
                status: None,
                menu: None,
                width: None,
                tail: layout.is_some_and(|layout| layout.tail).into(),
            },
            cx,
        )
    }

    /// The transcript's prose view. EXP-698: the feed reads at the chat
    /// rhythm, and its inline code takes the semantic tint.
    pub(super) fn prose(&self, key: SharedString, text: String) -> crate::markdown::MarkdownView {
        crate::markdown::MarkdownView::new(key, text)
            .chat(true)
            .autolink(true)
            .selectable(true)
            .images(self.images.clone())
    }
}
