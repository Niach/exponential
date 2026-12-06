//! The synced row, the wakeups and the viewer events (reset, replay, history).

use super::*;

impl SteerSessionView {
    // ── Synced row ─────────────────────────────────────────────────────────

    /// EXP-1211: re-derive the quick replies ([`domain::session_tree::
    /// composer_replies`]); repaints only when they changed.
    pub(super) fn refresh_replies(&mut self, cx: &mut gpui::Context<Self>) {
        let messages = crate::session_data::messages_of_session(&self.session_id, cx);
        let messages: Vec<&domain::rows::MessageRow> = messages.iter().collect();
        let replies = domain::session_tree::composer_replies(&self.session_id, &messages);
        if replies != self.replies {
            self.replies = replies;
            cx.notify();
        }
    }

    pub(super) fn refresh_row(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(store) = sync::Store::try_global(cx) else {
            return;
        };
        let row = store
            .collections()
            .sessions
            .read(cx)
            .get(&self.session_id)
            .cloned();
        // EXP-639: the redial loops treat the synced row as the truth —
        // a `no_such_session` for an ended run would otherwise park the
        // viewer in `Starting` forever. VAPP-174: both ways, so a row back
        // to running redials under `Starting` again.
        if let (Some(row), Some(handle)) = (row.as_ref(), self.source.handle()) {
            handle.note_session_status(row.is_ended());
            handle.note_persistent(row.is_persistent());
        }
        if row.as_ref().is_some_and(domain::rows::SessionRow::is_ended) {
            // EXP-724: a run that ended mid-compaction never sends `ended`.
            self.feed.clear_compaction();
        }
        let me = crate::queries::active_account(cx).map(|account| account.user_id);
        let may_message = row
            .as_ref()
            .is_some_and(|row| may_steer(row, me.as_deref()));
        // Android 0.14.134 (steer-enet.json ROW WAKE): the row saying its
        // device has the session now (the claim, a turn starting, a move)
        // cuts a starting backoff short.
        if let (Some(next), Some(handle)) = (row.as_ref(), self.source.handle()) {
            if steer::enet_steer::row_wakes(self.row.as_ref().map(wake_row).as_ref(), &wake_row(next)) {
                log::debug!("[ui] steer viewer {}: row wake", self.session_id);
                handle.note_row_wake();
            }
        }
        if self.row != row || self.may_message != may_message {
            // #EXP-1715: the stored pick changed (this send or another
            // client's): the composer follows it.
            let stored = row.as_ref().and_then(|row| row.scope_team_ids.clone());
            if stored != self.teams_seed {
                self.teams_picked = stored.clone();
                self.teams_seed = stored;
            }
            self.row = row;
            self.may_message = may_message;
            // EXP-1334: the synced row now says what a pick asked for — the
            // pick has settled.
            if let Some(row) = self.row.as_ref() {
                self.option_picks.drop_matching(row);
            }
            cx.notify();
        }
        // #EXP-1703: the loop also learns whether the row's host is away.
        self.note_host_offline(cx);
        // The ROOT's Guide rides the same collection (EXP-1294).
        self.refresh_guide(cx);
        self.sync_mention_source(cx);
    }

    /// EXP-790: point the composer's completion at the run's team — the same
    /// `#`-issue / `@`-member source the comment composer uses. A run with no
    /// resolvable team (an action, a repo-less chat) gets `None`, which is
    /// the plain-input behaviour on the same widget.
    pub(super) fn sync_mention_source(&mut self, cx: &mut gpui::Context<Self>) {
        let team_id = self.ref_team_id(cx);
        if team_id == self.mention_team {
            return;
        }
        self.mention_team = team_id.clone();
        self.mention.update(cx, |mention, _| {
            mention.set_source(team_id.map(crate::markdown::store_completion_source));
        });
    }

    pub(super) fn row_ended(&self) -> bool {
        self.row.as_ref().is_some_and(domain::rows::SessionRow::is_ended)
    }

    pub(super) fn device(&self, cx: &App) -> crate::queries::SessionDevicePresentation {
        let empty = crate::queries::SessionDevicePresentation {
            label: None,
            offline: false,
            online: false,
        };
        let (Some(row), Some(store)) = (self.row.as_ref(), sync::Store::try_global(cx)) else {
            return empty;
        };
        let devices = store.collections().devices.read(cx);
        let mut presentation = crate::queries::session_device_presentation(row, devices.iter(), chrono::Utc::now().timestamp_millis());
        // #EXP-2466 (cloud-device.json `devicePresence.pickable`): a cloud
        // device a send wakes (suspended, creating, resetting) is never the
        // paused / offline host; a failed one is.
        if let Some(host) = crate::queries::session_device_row(row, devices.iter()) {
            let presence = crate::cloud_device::presence(host, presentation.online, cx);
            if presence.badge.is_some() {
                presentation.offline = !presence.pickable;
            }
        }
        presentation
    }

    /// EXP-550: the host machine went offline — the run is paused, not dead,
    /// and no affordance may claim otherwise.
    ///
    /// Never for a run this process hosts: it is running right here, whatever
    /// the synced row's last heartbeat says.
    pub(super) fn paused(&self, cx: &App) -> bool {
        !self.row_ended() && !self.is_local() && self.device(cx).offline
    }

    // ── Wakeups (the web store's `kickAll`, EXP-696) ───────────────────────
    //
    // Without these the viewer's only way back from a dead socket is the 45s
    // staleness window plus a 3→30s redial backoff, so a chip could sit in
    // Starting/Reconnecting for half a minute after the laptop woke or the
    // host machine came back. The transport's own `kick` is deliberately
    // conservative (a healthy socket is left alone), so firing these freely
    // costs nothing.

    /// Nudge the socket to redial NOW if it is stuck. A no-op once the loop
    /// has stopped for good (ended, unauthorized, shut down). VAPP-169: the
    /// device-offline end has not, so these edges redial it and the replay
    /// swaps in over the empty transcript.
    pub(super) fn wake(&self, reason: &str) {
        let Some(handle) = self.source.handle() else {
            return;
        };
        if !handle.is_active() {
            return;
        }
        log::debug!("[ui] steer viewer {}: kick ({reason})", self.session_id);
        handle.kick();
    }

    /// The host machine flipped back online: its publisher is reachable
    /// again, so stop waiting out the backoff that was drawn while it slept.
    pub(super) fn note_device_edge(&mut self, cx: &App) {
        let offline = self.device(cx).offline;
        self.note_host_offline(cx);
        if std::mem::replace(&mut self.device_offline, offline) && !offline {
            self.wake("device online");
        }
    }

    /// #EXP-1703 (steer-enet.json A DEVICE THAT IS AWAY, web
    /// `noteHostOffline`): tell the loop whether the host is offline in
    /// presence, so a live row's NO FEED redials on the device-offline
    /// cadence instead of the starting backoff. Never for a run hosted here.
    pub(super) fn note_host_offline(&self, cx: &App) {
        if let Some(handle) = self.source.handle() {
            handle.note_host_offline(self.host_away(cx));
        }
    }

    /// #EXP-1703: the host device is offline in presence (unknown = online;
    /// never a run this process hosts) and the row is not ended.
    pub(super) fn host_away(&self, cx: &App) -> bool {
        !self.row_ended() && !self.is_local() && self.device(cx).offline
    }

    /// OUR connectivity came back (the sync pipeline's Ok ⇄ Offline edge —
    /// this app's `online` event).
    pub(super) fn note_network_edge(&mut self, cx: &App) {
        let offline = sync_offline(cx);
        if std::mem::replace(&mut self.sync_offline, offline) && !offline {
            self.wake("network back");
        }
    }

    /// Dial a `Remote` source that has no socket yet. Until it can (no
    /// steer runtime, nobody signed in) the view says steering is
    /// unavailable; the first successful dial clears that back to
    /// `Connecting`, and from there the viewer task reports the relay's own
    /// answer (a relay that is off says the same words, for good).
    pub(super) fn dial_pending(&mut self, cx: &mut gpui::Context<Self>) {
        if !self.pending_dial.is_pending() {
            return;
        }
        let FeedSource::Remote { handle } = &mut self.source else {
            return;
        };
        let session_id = self.session_id.clone();
        match self.pending_dial.attempt(|tx| spawn_viewer(&session_id, tx, cx)) {
            Some(dialled) => {
                *handle = Some(dialled);
                self.phase = ViewerPhase::Connecting;
                // #EXP-1703: the fresh loop starts knowing the host's presence.
                self.note_host_offline(cx);
                cx.notify();
            }
            None => {
                self.phase = ViewerPhase::Unauthorized {
                    detail: Some(STEER_UNAVAILABLE_DETAIL.to_string()),
                };
            }
        }
    }

    // ── Viewer events ──────────────────────────────────────────────────────

    /// One drained batch, then ONE [`Self::refresh_derived`]: it walks the
    /// whole feed, so a per-event call makes a replay quadratic.
    /// Tests: feed `events` as if the stream delivered them.
    /// #LOGS-7: the composer's field (the long-chat bench types into it).
    #[cfg(test)]
    pub(crate) fn composer_for_test(&self) -> Entity<TextareaState> {
        self.input.clone()
    }

    #[cfg(test)]
    pub(crate) fn feed_for_test(&self) -> &SteerFeed {
        &self.feed
    }

    #[cfg(test)]
    pub(crate) fn apply_events_for_test(&mut self, events: Vec<ViewerEvent>, cx: &mut gpui::Context<Self>) {
        self.apply_events(events, cx);
    }

    /// Test aid (#EXP-2520): whether a replay stages, and the feed's items.
    #[cfg(test)]
    pub(crate) fn feed_state_for_test(&self) -> (bool, usize) {
        (self.feed.is_staging(), self.feed.items().len())
    }

    /// Test aid (#EXP-2520): the view follows a restarted engine whose
    /// backlog is `backlog` (what `follow_local_engine` does past the
    /// engine itself: the feed restarts, the backlog arrives as local
    /// activity).
    #[cfg(test)]
    pub(crate) fn follow_engine_for_test(&mut self, backlog: Vec<steer::ActivityEvent>, cx: &mut gpui::Context<Self>) {
        self.restart_feed(cx);
        for event in backlog {
            self.feed.apply(event);
            if self.feed.is_staging() {
                self.arm_staging_swap(cx);
            }
        }
        self.refresh_derived();
        cx.notify();
    }

    pub(super) fn apply_events(&mut self, events: impl IntoIterator<Item = ViewerEvent>, cx: &mut gpui::Context<Self>) {
        let pulse = feed_pulse(&self.feed);
        let events: Vec<ViewerEvent> = events.into_iter().collect();
        self.record_feed(&events, cx);
        for event in events {
            // Per event: a compaction may start and end inside one batch.
            let was_compacting = self.feed.compacting().is_some();
            self.apply_event(event, cx);
            self.note_compaction(was_compacting, cx);
        }
        self.refresh_derived();
        self.note_feed_moved(pulse);
        self.keep_stream_slots(cx);
        cx.notify();
    }

    /// #EDE-105: what a relay view receives goes into the chat store (its
    /// live events and the older pages it scrolls in), so the chat opens
    /// from disk next time and its text is searchable offline.
    pub(super) fn record_feed(&self, events: &[ViewerEvent], cx: &App) {
        if !matches!(self.source, FeedSource::Remote { .. }) {
            return;
        }
        let mut wire = Vec::new();
        for event in events {
            match event {
                ViewerEvent::Activity(seq, activity) => wire.push((*seq, activity.clone())),
                ViewerEvent::HistoryPage { events, .. } => {
                    wire.extend(events.iter().filter_map(|(seq, activity)| Some(((*seq)?, activity.clone()))));
                }
                _ => {}
            }
        }
        crate::chat_store::record(&self.session_id, wire, cx);
    }

    pub(super) fn apply_event(&mut self, event: ViewerEvent, cx: &mut gpui::Context<Self>) {
        match event {
            ViewerEvent::Phase(phase) => self.note_phase(phase),
            ViewerEvent::Connected(connected) => {
                self.connected = connected;
                self.join_pending = connected;
                if !connected {
                    if self.feed.is_staging() {
                        // A partial replay of a room we are no longer joined to.
                        self.feed.discard_staging();
                    }
                    // A page asked for on that socket is not coming either
                    // (EXP-795): the relay drops the ask with the viewer, so
                    // the next scroll to the top may ask again.
                    self.history_request = None;
                }
            }
            ViewerEvent::Activity(seq, activity) => {
                // EXP-856: the duplicate toast rides the EVENT, not the feed
                // — one per agent id, before the row it becomes.
                self.note_duplicate_agent(&activity, cx);
                self.feed.apply_seq(Some(seq), activity);
                if self.feed.is_staging() {
                    self.arm_staging_swap(cx);
                }
            }
            ViewerEvent::Reset => {
                // #EXP-1412: the room's replay replaces the journal's seed
                // (and the room pages its history from here on).
                self.journal_seeded = false;
                self.local_history = None;
                if std::mem::take(&mut self.join_pending) {
                    self.feed.apply_join_reset();
                } else {
                    self.feed.apply_reset();
                }
                self.staging_started = Some(Instant::now());
                self.arm_staging_swap(cx);
            }
            ViewerEvent::Synced {
                first_seq,
                truncated,
            } => {
                // EXP-783: the replay names the span it covers, so pages the
                // reader had already scrolled back to load are kept rather
                // than swapped away.
                // A swap re-mints row ids over ranges the memo may still
                // hold, so its length-keyed entries are stale from here on.
                if self.feed.is_staging() {
                    self.edit_memo.clear();
                }
                self.feed.apply_synced_from(first_seq);
                self.history_truncated = truncated;
                self.replayed = true;
            }
            // EXP-783: an older page, requested by scrolling past the top of
            // what this client holds. It is PREPENDED, so every visible row
            // stays exactly where it is — and the window, pinned to the front
            // by the ask ([`Self::grow_window`]), already covers it.
            ViewerEvent::HistoryPage {
                request_id,
                events,
                done,
            } => {
                if self.history_request.as_deref() == Some(request_id.as_str()) {
                    if self.feed.prepend_page(events) == 0 {
                        self.history_exhausted = true;
                    }
                    if done {
                        self.history_request = None;
                    }
                }
            }
            ViewerEvent::Keepalive => {
                // EXP-656: a keepalive is also an end-of-replay signal for a
                // markerless republish — the beat means the burst is over.
                if self.feed.is_staging() {
                    // Re-minted ids: see the `Synced` arm above.
                    self.edit_memo.clear();
                    if self.feed.commit_on(steer::enet_steer::ReplayTrigger::Keepalive) {
                        self.replayed = true;
                    }
                }
            }
            ViewerEvent::LocalMessage(text) => {
                // EXP-861/EXP-873: sent while the agent is mid-turn or
                // compacting (the RAW slot values, ×4 parity), the message
                // lives in the queue bar until the agent takes it in, and its
                // `user_message` row arrives THEN — no echo: one here would
                // sit in the transcript ahead of the tool call the message
                // actually lands behind, and its dedupe would swallow the
                // real row.
                let unread = self.feed.turn_state() == steer::TurnState::Started
                    || self.feed.compacting().is_some();
                if !unread {
                    self.feed.push_local_message(&text);
                }
            }
        }
    }

    /// FEED-26 — every phase assignment that is not an END goes through here.
    /// The edge INTO `Live` starts the stale-activity clock: a run that has
    /// only just connected has not been quiet for anything yet, and its feed
    /// may not move for a while after the handshake.
    pub(super) fn note_phase(&mut self, phase: ViewerPhase) {
        if phase == ViewerPhase::Live && self.phase != ViewerPhase::Live {
            self.last_activity = std::time::Instant::now();
        }
        self.phase = phase;
    }

    /// Stamp the stale-activity clock when the feed actually moved between
    /// `before` and now (a latest-wins state kind — config, usage, the
    /// published diff — appends nothing and is not activity the reader can
    /// see).
    pub(super) fn note_feed_moved(&mut self, before: FeedPulse) {
        if feed_pulse(&self.feed) != before {
            self.last_activity = std::time::Instant::now();
        }
    }

    /// FEED-26: whole minutes of quiet, or `None` while the header must keep
    /// saying "Live" — see [`STALE_ACTIVITY_AFTER`]. Paused, awaiting an
    /// answer and compacting are all deliberate quiet: the header already
    /// says what is happening, and none of them is a stalled run.
    pub(super) fn stale_minutes(&self, paused: bool, awaiting: bool) -> Option<u64> {
        if paused || awaiting || self.phase != ViewerPhase::Live {
            return None;
        }
        if self.feed.compacting().is_some() {
            return None;
        }
        // EXP-848: "No activity for N min" under a pulsing "Working…" was a
        // contradiction — the header and the spinner disagreed because one
        // read the clock and the other nothing at all. With the turn slot the
        // answer is unambiguous: a run whose agent is mid-turn is thinking or
        // inside a long tool, which is not a stall. Quiet + NO turn in flight
        // is the real FEED-26 case, and that is what the caption now names.
        if self.working_now() {
            return None;
        }
        let quiet = self.last_activity.elapsed();
        (quiet >= STALE_ACTIVITY_AFTER).then(|| quiet.as_secs() / 60)
    }

    /// FEED-26 — the header's own beat. The feed is clock-free and a stalled
    /// run produces no events by definition, so the minute count needs a
    /// wakeup of its own; it only repaints once a live run is ACTUALLY quiet
    /// past the window (or, EXP-831, while a rate-limit wall counts down),
    /// so an ordinary session pays a timer and nothing else.
    pub(super) fn arm_stale_tick(&self, cx: &mut gpui::Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(STALE_TICK).await;
            if this
                .update(cx, |this, cx| {
                    let paused = this.paused(cx);
                    let awaiting = !this.active.is_empty();
                    // The wall check runs one tick PAST the expiry too: the
                    // last repaint is the one that takes the banner down.
                    let now_ms = chrono::Utc::now().timestamp_millis();
                    let wall = this.rate_limit_wall_showing(
                        now_ms - STALE_TICK.as_millis() as i64,
                    );
                    if wall || this.stale_minutes(paused, awaiting).is_some() {
                        cx.notify();
                    }
                })
                .is_err()
            {
                // The view is gone with its tab.
                return;
            }
        })
        .detach();
    }

    /// EXP-746 — one event off the in-process engine.
    ///
    /// `Activity` is the exact event the relay got, so it goes through the
    /// SAME `SteerFeed::apply` a remote session uses (that is what "one
    /// renderer, three sources" means); everything else is a local card and
    /// lands in [`crate::session_extras`]. The `tool_call_id` riding the
    /// activity is the join: the row it just appended is the row those cards
    /// hang off.
    pub(super) fn apply_local(
        &mut self,
        event: engine::LocalFeedEvent,
        _window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        match event {
            engine::LocalFeedEvent::Activity {
                event,
                tool_call_id,
            } => {
                let was_compacting = self.feed.compacting().is_some();
                let pulse = feed_pulse(&self.feed);
                let before = self.feed.items().last().map(|item| item.id);
                self.note_duplicate_agent(&event, cx);
                self.feed.apply(event);
                // #EXP-2520: a followed engine's backlog staging (`restart_feed`).
                if self.feed.is_staging() {
                    self.arm_staging_swap(cx);
                }
                if let Some(tool_call_id) = tool_call_id {
                    let after = self.feed.items().last().map(|item| item.id);
                    // Only a row that was actually APPENDED gets bound — a
                    // latest-wins kind (config/usage/diff) appends nothing.
                    if after != before {
                        if let Some(item) = after {
                            self.extras.bind(item, tool_call_id);
                        }
                    }
                }
                self.refresh_derived();
                self.note_feed_moved(pulse);
                self.note_compaction(was_compacting, cx);
                self.keep_stream_slots(cx);
            }
            engine::LocalFeedEvent::Phase(phase) => {
                // EXP-758: `Failed` is terminal too, and it arrives BEFORE
                // the `Ended` that used to be the only end edge here, so the
                // merge keeps its reason when that one lands.
                let over = matches!(
                    phase,
                    engine::EnginePhase::Ended | engine::EnginePhase::Failed(_)
                );
                self.note_phase(merge_ended_phase(&self.phase, viewer_phase(phase.clone())));
                // There is no socket on this path — "connected" is simply
                // whether the engine is still talking to us.
                self.connected = !over;
                if over {
                    // EXP-724: nothing is coming to close an open strip.
                    self.feed.clear_compaction();
                }
            }
            other => self.extras.apply(other),
        }
        cx.notify();
    }

    /// The run is over. Two callers, one edge: the engine's feed closing
    /// (with or without a final `Phase`), and the HOST's own exit callback,
    /// which can land a round trip before the synced row flips. A composer
    /// over a dead engine would silently swallow every message, so this is
    /// deliberately idempotent and never waits for the row.
    ///
    /// EXP-758: `failure` is the host's `EngineExit::error`. It is the one
    /// thing that may overwrite an end already recorded: the feed closing
    /// can beat the exit callback, and an empty transcript that only says
    /// "ended" is exactly the report this fixes.
    pub(crate) fn note_run_ended(
        &mut self,
        failure: Option<String>,
        cx: &mut gpui::Context<Self>,
    ) {
        self.connected = false;
        if !matches!(self.phase, ViewerPhase::Ended { .. }) || failure.is_some() {
            let next = ViewerPhase::Ended {
                outcome: failure.as_deref().map(failure_banner),
            };
            self.phase = merge_ended_phase(&self.phase, next);
            self.feed.clear_compaction();
        }
        // #EXP-1538: an ended session keeps no last-known slots.
        StreamSlotMemo::forget(&self.session_id, cx);
        cx.notify();
    }

    /// #EXP-1538 (dock.json LOCAL FIRST): a fresh RELAY view of a session
    /// that is not over starts from the slots this app last saw for it (the
    /// screen that held them may be gone), so THE Dock draws in the first
    /// frame instead of after the join's replay commits; that commit
    /// restates them. A local engine replays its own backlog at once. The
    /// hosting device's journal is fresher: when it seeded, the memo stays
    /// out. A seeded compaction arms its backstop like a live one.
    pub(super) fn seed_stream_slots(&mut self, cx: &mut gpui::Context<Self>) {
        if self.journal_seeded
            || crate::session_data::session(&self.session_id, cx).is_none_or(|row| row.is_ended())
        {
            return;
        }
        if let Some(slots) = StreamSlotMemo::last_known(&self.session_id, cx) {
            let was_compacting = self.feed.compacting().is_some();
            self.feed.seed_stream_slots(slots);
            self.slots_kept_at = self.feed.generation();
            self.note_compaction(was_compacting, cx);
        }
    }

    /// #EXP-1538: keep this live view's stream slots as the session's
    /// last-known ones whenever the committed feed moved (never mid-replay:
    /// the staged burst has not touched them yet).
    pub(super) fn keep_stream_slots(&mut self, cx: &mut App) {
        let live = matches!(self.source, FeedSource::Remote { .. } | FeedSource::Local { .. }) && self.run_open();
        if !live || self.feed.is_staging() || self.feed.generation() == self.slots_kept_at {
            return;
        }
        self.slots_kept_at = self.feed.generation();
        StreamSlotMemo::keep(&self.session_id, self.feed.stream_slots(), cx);
    }

    /// EXP-724: the feed reads no clock, so the [`COMPACTION_TIMEOUT`]
    /// backstop that keeps the strip from sticking is ours — armed on the
    /// edge into compacting, wherever that edge lands (a live frame, or the
    /// staged replay's swap).
    pub(super) fn note_compaction(&mut self, was_compacting: bool, cx: &mut gpui::Context<Self>) {
        if was_compacting || self.feed.compacting().is_none() {
            return;
        }
        self.compaction_generation += 1;
        let generation = self.compaction_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COMPACTION_TIMEOUT).await;
            let _ = this.update(cx, |this, cx| {
                if this.compaction_generation != generation {
                    return;
                }
                this.feed.clear_compaction();
                cx.notify();
            });
        })
        .detach();
    }

    /// EXP-656: a replay that never sends `activity_synced` commits on the
    /// caller's quiet window ([`REPLAY_QUIET`]), and unconditionally at
    /// [`REPLAY_MAX`].
    ///
    /// EXP-776: ONE task per staging window. Every buffered event lands here,
    /// stamps [`Self::staging_last_event`] and returns; the single loop reads
    /// that stamp on its tick and disarms itself when it swaps, when the
    /// staging was discarded, or when the view is gone.
    pub(super) fn arm_staging_swap(&mut self, cx: &mut gpui::Context<Self>) {
        self.staging_last_event = Instant::now();
        if self.staging_armed {
            return;
        }
        self.staging_armed = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(STAGING_TICK).await;
            let Ok(done) = this.update(cx, |this, cx| {
                if !this.feed.is_staging() {
                    this.staging_started = None;
                    this.staging_armed = false;
                    return true;
                }
                let capped = this
                    .staging_started
                    .is_some_and(|started| started.elapsed() >= REPLAY_MAX);
                let trigger = if capped {
                    Some(steer::enet_steer::ReplayTrigger::Cap)
                } else if this.staging_last_event.elapsed() >= REPLAY_QUIET {
                    Some(steer::enet_steer::ReplayTrigger::Quiet)
                } else {
                    None
                };
                // #FEED-327: a JOIN replay waits for its marker (or a
                // keepalive) whatever its pauses: the painted tail stays.
                let kind = this.feed.staging_kind();
                let trigger = trigger.filter(|&trigger| kind.is_some_and(|kind| steer::enet_steer::replay_commits(kind, trigger)));
                if let Some(trigger) = trigger {
                    let was_compacting = this.feed.compacting().is_some();
                    let pulse = feed_pulse(&this.feed);
                    // Re-minted ids: see the `ViewerEvent::Synced` arm.
                    this.edit_memo.clear();
                    this.feed.commit_on(trigger);
                    this.replayed = true;
                    this.refresh_derived();
                    this.note_feed_moved(pulse);
                    this.note_compaction(was_compacting, cx);
                    this.staging_started = None;
                    this.staging_armed = false;
                    cx.notify();
                    return true;
                }
                false
            }) else {
                return;
            };
            if done {
                return;
            }
        })
        .detach();
    }
}
