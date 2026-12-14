//! The view's construction: its sources, the journal seed, the Teams pick, the transcript origin.

use super::*;

impl SteerSessionView {
    /// EXP-746 — the view over any [`FeedSource`]. A `Remote` source with no
    /// handle yet is DIALLED here and the socket stays up for the view's
    /// whole life; `Local` and `Replay` bring their own engine session.
    pub(crate) fn with_source(
        session_id: String,
        source: FeedSource,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> Self {
        // EXP-1294: THE session composer field. EXP-724: the `/` menu is
        // invisible until it is typed, so the placeholder is the only hint
        // it exists; every agent's catalog is non-empty, which is why this is
        // a constant here and a conditional on web/Android.
        let (input, mention) =
            crate::composer::session_composer_field(COMPOSER_PLACEHOLDER, window, cx);

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(
            &input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                // EXP-724: the `/` menu is a pure function of the draft, so
                // the change event is the only thing that opens or closes it.
                InputEvent::Change => {
                    this.refresh_slash(cx);
                    cx.notify();
                }
                _ => {}
            },
        ));
        if let Some(store) = sync::Store::try_global(cx) {
            let collections = store.collections().clone();
            let shared_state = store.state();
            subscriptions.push(cx.observe(&collections.sessions, |this, _, cx| {
                this.refresh_row(cx);
            }));
            // EXP-1211: the quick replies follow the synced `replies` card.
            subscriptions.push(cx.observe(&collections.messages, |this, _, cx| {
                this.refresh_replies(cx);
            }));
            // EXP-776: the chip memo is only as fresh as the issues and
            // statuses it was read from (glyph and tint are part of a chip).
            subscriptions.push(cx.observe(&collections.issues, |this, _, cx| {
                this.chip_cache.borrow_mut().clear();
                cx.notify();
            }));
            subscriptions.push(cx.observe(&collections.issue_statuses, |this, _, cx| {
                this.chip_cache.borrow_mut().clear();
                cx.notify();
            }));
            // EXP-696 wakeup #1: the host machine came back (the devices
            // shape's `last_seen_at` moved back inside the online window).
            subscriptions.push(cx.observe(&collections.devices, |this, _, cx| {
                this.note_device_edge(cx);
                cx.notify();
            }));
            // …#2: our own connectivity came back. `SharedState` notifies on
            // the Ok ⇄ Offline transition, which is this app's `online`
            // event — the control channel keeps no connect callback of its
            // own, and the same outage that killed its socket killed the
            // viewer's.
            subscriptions.push(cx.observe(&shared_state, |this, _, cx| {
                this.note_network_edge(cx);
                // …and the session edge itself: a tab built before anyone
                // was signed in dials the moment an account is active.
                this.dial_pending(cx);
            }));
        }
        // …#3: the window came forward — the desktop's `visibilitychange`.
        // A lid closed for hours leaves a half-open socket behind that no
        // close frame is ever coming for; this is the same edge
        // `Store::kick_if_stale` hangs off in the shell.
        subscriptions.push(cx.observe_window_activation(window, |this, window, _cx| {
            if window.is_window_active() {
                this.wake("window activated");
            }
        }));

        // The socket task publishes into this channel; the drain applies it
        // on the gpui foreground (the `steer_wiring` recipe), a batch at a
        // time: `recv_async` never suspends while the channel holds a
        // backlog, so a loop over single events would hold the whole replay
        // of a long chat in one poll, with no frame or input between events.
        let (events_tx, events_rx) = flume::unbounded::<ViewerEvent>();
        let drain = cx.spawn(async move |this, cx| {
            while let Ok(first) = events_rx.recv_async().await {
                let batch = next_batch(first, &events_rx);
                if this
                    .update(cx, |this, cx| this.apply_events(batch, cx))
                    .is_err()
                {
                    return;
                }
                cx.background_executor().timer(Duration::ZERO).await;
            }
        });

        let transport = crate::queries::attachment_transport(cx);
        let image_cache = cx.new(|_| crate::markdown::ImageCache::new(transport));
        // #FEED-219: an untouched composer follows its synced draft
        // (`sync_composer_draft` on the next frame); the view going away
        // writes what is pending.
        if let Some(store) = sync::Store::try_global(cx) {
            let drafts = store.collections().composer_drafts.clone();
            subscriptions.push(cx.observe(&drafts, |this, _, cx| {
                this.composer_draft.reconcile(cx);
                cx.notify();
            }));
        }
        subscriptions.push(cx.on_release(|this, cx| this.composer_draft.leave(cx)));
        let mut this = Self {
            composer_draft: crate::composer_drafts::DraftField::new(
                Some(domain::composer_draft::Target::new(domain::composer_draft::Kind::Session, session_id.clone())),
                None,
            ),
            draft_seen: String::new(),
            session_id: session_id.clone(),
            row: None,
            teams_picked: None,
            teams_seed: None,
            editor_device: None,
            editor_runner: None,
            may_message: false,
            guide_results: None,
            feed: SteerFeed::new(),
            slots_kept_at: 0,
            source,
            pending_dial: PendingDial(None),
            context_legend_open: false,
            phase: ViewerPhase::Connecting,
            connected: false,
            device_offline: false,
            sync_offline: false,
            staging_armed: false,
            staging_last_event: Instant::now(),
            staging_started: None,
            join_pending: false,
            compaction_generation: 0,
            input,
            mention,
            mcp: None,
            mcp_requested: false,
            design_system: None,
            design_requested: false,
            mcp_attempts: 0,
            mcp_draft: None,
            computer_use_draft: Default::default(),
            mcp_picker_open: false,
            option_picks: OptionPicks::default(),
            configure_queue: std::collections::VecDeque::new(),
            configure_busy: false,
            mention_team: None,
            inline: None,
            editing_step: None,
            // Seeded TRUE: a view built over an already-pending card takes
            // the keyboard on its first frame (the hide edge fires once).
            composer_shown: true,
            focused_subagent: None,
            answer_cursor: None,
            answer_cursor_for: None,
            slash: None,
            slash_dismissed_for: None,
            pending_images: PendingImages::default(),
            tree_scope: false,
            hide_empty_replay: false,
            replayed: false,
            composer_ids: ComposerIds::session(),
            composer_doc: chat_tab_composer::ComposerDoc::default(),
            composer_placeholder: SharedString::new_static(COMPOSER_PLACEHOLDER),
            sending: false,
            notice: None,
            picked: HashMap::new(),
            images: image_cache,
            find: None,
            expanded_groups: HashSet::new(),
            expanded_bodies: HashSet::new(),
            extras: crate::session_extras::LocalExtras::default(),
            view_width: std::rc::Rc::new(std::cell::Cell::new(px(0.))),
            edit_memo: Default::default(),
            test_results: HashMap::new(),
            expanded_edit_rows: HashMap::new(),
            derived_for: None,
            subagents: Vec::new(),
            queue_waits: Vec::new(),
            background_seen: HashMap::new(),
            queue_completed_open: false,
            open_work_folds: HashSet::new(),
            work_holds: Default::default(),
            duplicates: Vec::new(),
            expanded_cards: HashSet::new(),
            duplicates_notified: HashSet::new(),
            expanded_extras: HashSet::new(),
            pruned_before: 0,
            window_from: None,
            extend_window: false,
            deep_link_page: None,
            deep_link_mark: None,
            deep_link: None,
            history_request: None,
            history_truncated: false,
            history_exhausted: false,
            history_requests: 0,
            feed_epoch: 0,
            projection_key: None,
            layout_key: None,
            local_history: None,
            // A session tab opens on its newest rows (the question waiting
            // for an answer, the composer's context) and every appended row
            // keeps it there: the transcript starts FOLLOWING.
            chat: crate::chat_tab_transcript::ChatTranscript::new(),
            chat_cycle: Default::default(),
            rows: Vec::new(),
            orphan_workflows: Vec::new(),
            check_ins: HashMap::new(),
            call_fold: CallFold::default(),
            row_keys: Vec::new(),
            synthetic_keys: Vec::new(),
            active: HashSet::new(),
            transcript: Vec::new(),
            row_layout_at: HashMap::new(),
            transcript_origin: None,
            conv_cards: Vec::new(),
            elicitation_cards: None,
            conv_prints: Vec::new(),
            conv_anchors: HashMap::new(),
            conv_unanchored: Vec::new(),
            conv_open: Vec::new(),
            tree_suggestions: Vec::new(),
            conv_trailing: Vec::new(),
            own_tail: Vec::new(),
            own_tail_key: None,
            own_tail_expiry: None,
            own_tail_timer: None,
            synced_tail: Vec::new(),
            synced_tail_key: None,
            synced_tail_all: Vec::new(),
            find_widen: None,
            no_feed_scroll: gpui::ScrollHandle::new(),
            offline_line: None,
            conv_memo: None,
            relay_asks: HashMap::new(),
            relay_asks_key: None,
            queue_from: None,
            own_asks: Vec::new(),
            conv_base: 0,
            tree_asks: None,
            dock: cx.new(|_| crate::dock::DockState::default()),
            waits: Default::default(),
            replies: None,
            working: false,
            journal_seeded: false,
            tail_read_since: None,
            dev_scrolled_to: None,
            dev_centred: false,
            chips: None,
            chip_cache: Default::default(),
            focus_handle: cx.focus_handle(),
            _drain: drain,
            _subscriptions: subscriptions,
        };
        this.refresh_row(cx);
        this.refresh_replies(cx);
        this.arm_wall_tick(cx);
        this.arm_working_tick(cx);
        // Seed the wakeup edges from the world as it is right now, so the
        // first observer call is a comparison rather than a false edge.
        this.device_offline = this.device(cx).offline;
        this.sync_offline = sync_offline(cx);
        // Only the relay source dials — and only when the caller did not hand
        // one in. A local source subscribes to its engine instead: same
        // reducer, same rendering, no socket.
        if let FeedSource::Remote { handle: None } = &this.source {
            this.pending_dial = PendingDial(Some(events_tx));
            this.dial_pending(cx);
            this.seed_from_journal(cx);
        }
        // EXP-773: a journal source is the whole transcript, already on disk.
        // Fold it into the SAME reducer the wire feeds, then mark the run
        // over: there is nothing to connect to and nothing to steer.
        // Large chats: read and folded off the main thread, its REPLAY TAIL
        // only (the rest pages in on the way up).
        if matches!(this.source, FeedSource::Journal { .. }) {
            this.connected = false;
            this.phase = ViewerPhase::Ended { outcome: None };
            this.read_journal(cx);
        }
        if let Some(session) = this.source.session().cloned() {
            // EXP-746 review UI-2: seed the phase from the engine, so a view
            // built over a run that has been live for an hour is steerable on
            // its FIRST paint rather than after the replay reaches it.
            if let Some(phase) = session.phase() {
                // EXP-758: a view attached AFTER the run failed seeds the
                // reason too: `Failed` is as terminal as `Ended` here.
                this.connected = !matches!(
                    phase,
                    engine::EnginePhase::Ended | engine::EnginePhase::Failed(_)
                );
                this.phase = viewer_phase(phase.clone());
            }
            this.subscribe_local(&session, window, cx);
        }
        // #EXP-1383: a LOCAL source follows its session's engine. An agent's
        // `/new` (and any revive) ends the engine process and launches a
        // FRESH one for the same row; a view still bound to the old engine
        // showed its last turn forever and nothing the new one did.
        // #EXP-1389: a RELAY view of a live row follows too: once this
        // process hosts the session (a revive, a pickup after the view was
        // built), the view reads the engine instead of waiting on a room.
        if matches!(this.source, FeedSource::Local { .. } | FeedSource::Remote { .. }) {
            let local = crate::coding_flow::LocalSessions::global(cx);
            this._subscriptions.push(cx.observe_in(&local, window, |this, _, window, cx| {
                this.follow_local_engine(window, cx);
            }));
        }
        this
    }

    /// Drain `session`'s local feed into this view. `subscribe` replays the
    /// buffered backlog first, so a view built long after the run started (a
    /// reopened tab, a rebuilt screen) sees the whole session and not just
    /// the tail.
    pub(super) fn subscribe_local(&mut self, session: &engine::EngineSession, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let events = session.subscribe();
        self._drain = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv_async().await {
                if this
                    .update_in(cx, |this, window, cx| this.apply_local(event, window, cx))
                    .is_err()
                {
                    return;
                }
            }
            // The engine dropped its sender: the run is over, whether or
            // not a `Phase(Ended)` made it out first.
            let _ = this.update(cx, |this, cx| {
                // The reason, if there was one, already arrived as
                // `Phase(Failed)` (EXP-758); this edge only closes.
                this.note_run_ended(None, cx);
            });
        });
    }

    /// #EXP-1383: re-bind a LOCAL source whose engine finished to the live
    /// engine that now hosts the same session here (the agent's `/new`
    /// restart, a revive): a fresh feed over the new engine, its phase seeded
    /// like a fresh view's. A live engine of ours, or none hosted here, is
    /// left alone.
    pub(super) fn follow_local_engine(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let current_done = match &self.source {
            FeedSource::Local { session } => session.is_done(),
            // #EXP-1389: a relay view has no engine of its own: any live one
            // hosting this session here wins.
            FeedSource::Remote { .. } => true,
            FeedSource::Replay { .. } | FeedSource::Journal { .. } => return,
        };
        let next = crate::coding_flow::LocalSessions::global_ref(cx)
            .and_then(|sessions| sessions.read(cx).session_by_id(&self.session_id).map(|entry| entry.host.session.clone()));
        let Some(next) = next else {
            return;
        };
        if !follows_engine(current_done, next.is_done()) {
            return;
        }
        if let FeedSource::Remote { handle: Some(handle) } = &self.source {
            handle.shutdown();
        }
        self.pending_dial = PendingDial(None);
        self.journal_seeded = false;
        self.local_history = None;
        self.history_truncated = false;
        log::info!("[ui] session {}: the view follows its restarted engine", self.session_id);
        self.restart_feed(cx);
        self.phase = next.phase().map(viewer_phase).unwrap_or(ViewerPhase::Connecting);
        self.connected = !matches!(self.phase, ViewerPhase::Ended { .. });
        self.subscribe_local(&next, window, cx);
        self.source = FeedSource::Local { session: next };
        cx.notify();
    }

    /// The feed a followed engine starts over (#EXP-1383): its backlog (the
    /// same history, then whatever woke it) replaces this feed. #EXP-2520
    /// (chats.json FOLLOW): a chat's engine is released after a quiet spell
    /// and comes back when a new message arrives, so a reader up in the
    /// history must stay where they read: the backlog STAGES like a
    /// republish and swaps in as ONE change (the rows keep their ids, the
    /// window and the reader's anchor hold, the new rows count into the
    /// hint). Only a reader on the tail (or an empty feed) starts fresh at
    /// the newest row, as before.
    pub(super) fn restart_feed(&mut self, cx: &mut gpui::Context<Self>) {
        self.extras = crate::session_extras::LocalExtras::default();
        self.picked.clear();
        self.answer_cursor = None;
        self.answer_cursor_for = None;
        if !self.chat.following() && !self.feed.is_empty() {
            self.feed.apply_reset();
            self.staging_started = Some(Instant::now());
            self.arm_staging_swap(cx);
            return;
        }
        self.feed = SteerFeed::new();
        self.feed_epoch += 1;
        self.derived_for = None;
        self.refresh_derived();
        self.chat.scroll_to_end();
    }

    /// #EXP-1389: a relay view of a LIVE row this machine ran (an idle
    /// session whose process went away, a publisher that stopped) starts
    /// from the device's own journal: the relay answers `no_such_session`
    /// until a publisher is back, and the screen sat on "The agent is
    /// starting" forever while the transcript was on this disk. The room's
    /// replay (`activity_reset`) replaces it once the run publishes again.
    ///
    /// #EXP-1412: the file is read off the UI thread. The memo's slots wait
    /// for the answer: a journal is fresher and keeps them out.
    ///
    /// #EDE-105: any other session with a row opens from the CHAT STORE (what
    /// this desktop received of it before, on the device it is on now),
    /// read the same way; the room's replay replaces it the same way.
    pub(super) fn seed_from_journal(&mut self, cx: &mut gpui::Context<Self>) {
        let row = crate::session_data::session(&self.session_id, cx).filter(|_| self.feed.is_empty());
        let Some(row) = row else {
            self.seed_stream_slots(cx);
            return;
        };
        // The device id is asked for only with a row: no row, no store.
        if may_seed_from_journal(&row, &crate::queries::own_device_id(cx)) {
            self.note_tail_read(cx);
            self.read_journal(cx);
            return;
        }
        let (Some(store), Some(device_id)) = (crate::chat_store::store(cx), row.device_id.clone().filter(|device| !device.is_empty())) else {
            self.seed_stream_slots(cx);
            return;
        };
        self.note_tail_read(cx);
        let session_id = self.session_id.clone();
        let read = cx.background_spawn(async move {
            let started = Instant::now();
            let read = crate::chat_store::read_events(&store, &session_id, &device_id).map(fold_tail);
            if read.is_some() {
                log::info!("[chat-store] {session_id} opened from the store in {} ms", started.elapsed().as_millis());
            }
            read
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| this.apply_journal_read(read, cx));
        })
        .detach();
    }

    /// Large chats: this device's journal for the session, read, cut to its
    /// REPLAY TAIL and FOLDED off the main thread ([`read_journal_tail`]);
    /// the view only swaps the folded feed in.
    pub(super) fn read_journal(&mut self, cx: &mut gpui::Context<Self>) {
        let data_dir = crate::coding_flow::coding_data_dir(cx);
        let session_id = self.session_id.clone();
        let read = cx.background_spawn(async move { read_journal_tail(&data_dir, &session_id) });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| this.apply_journal_read(read, cx));
        })
        .detach();
    }

    /// #FEED-327 (OPEN WAIT): the stored tail read is out; a frame after
    /// [`steer::enet_steer::STORED_TAIL_WAIT`] stops holding the view.
    pub(super) fn note_tail_read(&mut self, cx: &mut gpui::Context<Self>) {
        self.tail_read_since = Some(Instant::now());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(steer::enet_steer::STORED_TAIL_WAIT).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// #FEED-327 (steer-enet.json OPEN WAIT, `openWaitCases`): an empty
    /// view still waiting for its stored tail draws nothing yet.
    pub(super) fn open_waits(&self) -> bool {
        let waited = self.tail_read_since.map(|since| since.elapsed());
        steer::enet_steer::open_waits(waited.is_some(), waited.unwrap_or_default())
    }

    /// The journal's answer: too late if the room's replay or a followed
    /// engine got here first (a relay view's seed).
    pub(super) fn apply_journal_read(&mut self, read: Option<JournalTail>, cx: &mut gpui::Context<Self>) {
        if self.tail_read_since.take().is_some() {
            cx.notify();
        }
        let seed = matches!(self.source, FeedSource::Remote { .. });
        if !self.feed.is_empty() || self.feed.is_staging() || !(seed || matches!(self.source, FeedSource::Journal { .. })) {
            return;
        }
        let Some(read) = read.filter(|read| !read.feed.is_empty()) else {
            if seed {
                self.seed_stream_slots(cx);
            }
            return;
        };
        self.feed = read.feed;
        self.feed_epoch += 1;
        self.derived_for = None;
        self.history_truncated = read.older.is_some();
        self.history_exhausted = false;
        self.local_history = read.older;
        self.refresh_derived();
        self.journal_seeded = seed;
        self.chat.scroll_to_end();
        cx.notify();
    }

    /// The coding agent behind this session, for the usage sheet's account
    /// and windows, Account › and the usage wall. #EXP-1791: a REMOTE run
    /// reads `sessions.cli` (NULL = claude, [`slash_commands::run_agent`]).
    /// Always `Some`; the `Option` stays for the callers' signatures.
    pub(crate) fn builtin_agent(&self) -> Option<coding::CodingAgent> {
        if let Some(session) = self.source.session() {
            return Some(session.agent());
        }
        Some(slash_commands::run_agent(
            self.row.as_ref().and_then(|row| row.cli.as_deref()),
        ))
    }

    /// #EXP-1715: this is the viewer's own Assistant conversation (its ROOT;
    /// the Teams pick rides its sends).
    pub(super) fn to_assistant(&self, cx: &App) -> bool {
        self.row.as_ref().is_some_and(|row| {
            row.is_root()
                && row
                    .agent_id
                    .as_deref()
                    .and_then(|agent_id| crate::session_data::agent_def(agent_id, cx))
                    .is_some_and(|agent| crate::teams_pick::is_my_assistant(&agent, cx))
        })
    }

    /// #EXP-2122 (composer-menu.json `teamsPick`): a PLAIN root's own team,
    /// for its starter (its Teams pick: that team and the others picked).
    pub(super) fn plain_team(&self, cx: &App) -> Option<String> {
        let row = self.row.as_ref()?;
        let me = crate::queries::active_account(cx).map(|account| account.user_id);
        (row.is_root() && row.agent_id.is_none() && row.app_id.is_none() && me.is_some() && row.user_id == me).then(|| row.team_id.clone()).flatten()
    }

    /// The Teams pick as the scope pill and the chips hold it; `None` = this
    /// composer has none.
    pub(super) fn teams_shown(&self, teams: &[crate::teams_pick::PickTeam], cx: &App) -> Option<crate::teams_pick::TeamsPick> {
        if self.to_assistant(cx) {
            return Some(self.teams_picked.clone());
        }
        let own = self.plain_team(cx)?;
        Some(Some(crate::teams_pick::plain_teams_pick(&own, self.teams_seed.as_deref(), self.teams_picked.as_deref(), teams).shown))
    }

    /// What the next send carries as `scopeTeamIds` (`None` = left out).
    pub(super) fn teams_scope(&self, cx: &App) -> Option<Option<Vec<String>>> {
        if self.to_assistant(cx) {
            return Some(self.teams_picked.clone());
        }
        let own = self.plain_team(cx)?;
        crate::teams_pick::plain_teams_pick(&own, self.teams_seed.as_deref(), self.teams_picked.as_deref(), &crate::teams_pick::pick_teams(cx)).scope
    }

    /// #EXP-1715: a changed Teams pick lands on this composer (its events
    /// run inside this view's update: never another one).
    pub(super) fn set_teams(&mut self, next: crate::teams_pick::TeamsPick, cx: &mut gpui::Context<Self>) {
        self.teams_picked = match self.plain_team(cx) {
            Some(own) => Some(crate::teams_pick::plain_others(&own, next, &crate::teams_pick::pick_teams(cx))),
            None => next,
        };
        cx.notify();
    }

    /// #EXP-1736: the origin its host set ([`Self::set_transcript_origin`]).
    pub(crate) fn transcript_origin_xref(&self) -> Option<&domain::session_tree::SessionXref> {
        self.transcript_origin.as_ref()
    }

    /// #EXP-1736: the host's S-3 origin (the chat's `origin` of the
    /// session open in place): its prompt reads as that session's bubble.
    pub(crate) fn set_transcript_origin(
        &mut self,
        origin: Option<domain::session_tree::SessionXref>,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.transcript_origin != origin {
            self.transcript_origin = origin;
            cx.notify();
        }
    }

    /// #EXP-1736: the session a synced session id names (its display
    /// title, else `fallback`; its agent).
    pub(super) fn transcript_session(
        session_id: &str,
        fallback: Option<&str>,
        cx: &App,
    ) -> Option<domain::transcript_grouping::TranscriptSession> {
        let row = crate::session_data::session(session_id, cx);
        let title = crate::session_data::session_title_of(session_id, cx)
            .or_else(|| fallback.map(str::to_string))?;
        Some(domain::transcript_grouping::TranscriptSession {
            id: session_id.to_string(),
            title,
            agent_id: row.and_then(|row| row.agent_id).filter(|id| !id.is_empty()),
        })
    }
}
