//! The cached row projection, the feed window and the list sync.

use super::*;

impl SteerSessionView {
    /// #EXP-1736: the raw feed's rows under transcript-grouping.json: the
    /// agent's narration = its message, a person's prompt = the viewer's own
    /// unless it parses as a session input ([`domain::transcript_grouping::cross_session_input`],
    /// that session's message), the work lines (tools, thoughts, edits,
    /// subagents) = trace, every card full. The S-3 origin (from the rows:
    /// the host's, else the parent) + `from_start` (the window holds the
    /// feed's very first row) go to the grouping, whose ONE origin rule
    /// turns the first message into the origin's bubble.
    pub(super) fn refresh_transcript_layout(&mut self, from_start: bool, cx: &App) {
        use domain::transcript_grouping::{
            feed_input, transcript_layout, FeedInput, TranscriptChat, TranscriptInput, TranscriptItem, TranscriptItemKind,
        };
        const VIEWER: &str = "viewer";
        let items = self.feed.items();
        let row = self.row.as_ref();
        let title = crate::session_data::session_title_of(&self.session_id, cx)
            .or_else(|| row.and_then(|row| row.title.clone()))
            .unwrap_or_default();
        let origin = match self.transcript_origin.as_ref() {
            Some(xref) => Some(crate::session_chat::xref_session(xref)),
            None => row
                .and_then(|row| row.parent_id.as_deref())
                .filter(|id| !id.is_empty())
                .and_then(|parent| Self::transcript_session(parent, None, cx)),
        };
        // #EXP-1990: a teammate's row is theirs (a shared chat, a team
        // agent's group chat); a row no synced message names stays the
        // viewer's, as before.
        let viewer = crate::queries::active_account(cx)
            .map(|account| account.user_id)
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| VIEWER.to_string());
        let mut authors = PersonAuthors::of(&crate::session_data::messages_of_session(&self.session_id, cx), &viewer);
        let mut input = TranscriptInput {
            viewer_id: Some(viewer.clone()),
            members: authors.as_ref().map(|authors| authors.members(cx)).unwrap_or_default(),
            chat: TranscriptChat {
                session_id: self.session_id.clone(),
                title,
                agent_id: row.and_then(|row| row.agent_id.clone()).filter(|id| !id.is_empty()),
                origin_session_id: origin.as_ref().map(|origin| origin.id.clone()),
                from_start,
            },
            ..TranscriptInput::default()
        };
        if let Some(agent) = input.chat.agent_id.as_deref() {
            if let Some(name) = crate::session_data::agent_def(agent, cx).and_then(|def| def.name).filter(|name| !name.trim().is_empty()) {
                input.agents.push(domain::transcript_grouping::TranscriptAgent { id: agent.to_string(), name });
            }
        }
        input.sessions.extend(origin);
        let mut kinds: Vec<TranscriptItemKind> = Vec::with_capacity(self.rows.len());
        for spec in &self.rows {
            let id = spec.id().to_string();
            let item = match spec {
                FeedRowSpec::Single { item, .. } => match items.get(*item).map(|item| (item, &item.kind)) {
                    Some((_, FeedKind::Narration { .. })) => {
                        TranscriptItem::message(id, domain::contract::MESSAGE_AUTHOR_KIND_AGENT, None, None)
                    }
                    // #EXP-1943: a call's report = its card, full width.
                    Some((item, FeedKind::UserMessage { .. })) if self.call_fold.is_call_report(item.id) => TranscriptItem::full(id),
                    Some((_, FeedKind::UserMessage { text, .. }))
                        if domain::chats::command_divider(text).is_none() && parse_command(text, self.agent()).is_none() =>
                    {
                        match feed_input(text) {
                            // #FEED-317: a schedule line = THE tool-group
                            // row, a trace of the chat's own agent.
                            Some(FeedInput::Marker { .. }) if self.check_ins.contains_key(&spec.id()) => TranscriptItem::trace(id),
                            // #EXP-1772: a system input = THE marker, full width.
                            Some(FeedInput::Marker { .. }) => TranscriptItem::full(id),
                            // #EXP-2071: a press without a body = THE marker too.
                            _ if domain::chat_express::parse_action_input(text).is_some_and(|(_, body)| body.trim().is_empty()) => {
                                TranscriptItem::full(id)
                            }

                            Some(FeedInput::Relay { name, session_id, .. }) => {
                                if !input.sessions.iter().any(|session| session.id == session_id) {
                                    let known = Self::transcript_session(&session_id, Some(name.as_str()), cx);
                                    input.sessions.extend(known);
                                }
                                TranscriptItem::message(
                                    id,
                                    domain::contract::MESSAGE_AUTHOR_KIND_AGENT,
                                    None,
                                    Some(session_id.as_str()),
                                )
                            }
                            // #EXP-1990 (MEMBER INPUTS): a group chat's line
                            // names its member: theirs (the viewer's own =
                            // their own bubble), under the synced member's
                            // name, else the line's.
                            Some(FeedInput::Member { name, user_id, body }) => {
                                // The synced rows stay in step for any bare
                                // line after it.
                                let _ = authors.as_mut().and_then(|authors| authors.next(&body));
                                let synced = (user_id != viewer).then(|| synced_member_name(&user_id, cx)).flatten();
                                member_line_item(id, &user_id, &name, &viewer, synced, &mut input.members)
                            }
                            // No member line (a plain shared chat): the
                            // synced row's author.
                            None => {
                                let author = authors.as_mut().and_then(|authors| authors.next(text));
                                TranscriptItem::message(
                                    id,
                                    domain::contract::MESSAGE_AUTHOR_KIND_USER,
                                    Some(author.as_deref().unwrap_or(viewer.as_str())),
                                    None,
                                )
                            }
                        }
                    }
                    // #EXP-1864: a notice = THE marker, full width.
                    Some((item, FeedKind::Tool { .. })) if item.is_notice() => TranscriptItem::full(id),
                    Some((item, FeedKind::Tool { .. })) if self.workflow_of(item).is_none() => TranscriptItem::trace(id),
                    Some((_, FeedKind::Thought { .. } | FeedKind::Subagent { .. })) => TranscriptItem::trace(id),
                    _ => TranscriptItem::full(id),
                },
                FeedRowSpec::ToolRun { .. }
                | FeedRowSpec::Edits { .. }
                | FeedRowSpec::ExpRun { .. }
                | FeedRowSpec::Subagent { .. } => TranscriptItem::trace(id),
                FeedRowSpec::Ask { .. } => TranscriptItem::full(id),
            };
            kinds.push(item.kind);
            input.items.push(item);
        }
        // #FEED-260: the synced tail continues the feed's grouping (its rows
        // sit right after the feed's last).
        for (index, row) in self.synced_tail.iter().enumerate() {
            let id = synthetic_row_id(index).unwrap_or(ORPHAN_ROW_BASE).to_string();
            let item = if row.agent {
                TranscriptItem::message(id, domain::contract::MESSAGE_AUTHOR_KIND_AGENT, None, None)
            } else if domain::chat_express::parse_action_input(&row.text).is_some_and(|(_, body)| body.trim().is_empty()) {
                TranscriptItem::full(id)
            } else {
                TranscriptItem::message(
                    id,
                    domain::contract::MESSAGE_AUTHOR_KIND_USER,
                    Some(row.author_id.as_deref().unwrap_or(viewer.as_str())),
                    None,
                )
            };
            kinds.push(item.kind);
            input.items.push(item);
        }
        let layouts = transcript_layout(&input);
        self.row_layout_at = self.rows.iter().enumerate().map(|(ix, spec)| (spec.id(), ix)).collect();
        let feed_rows = self.rows.len();
        self.row_layout_at.extend(
            (0..self.synced_tail.len()).filter_map(|index| synthetic_row_id(index).map(|id| (id, feed_rows + index))),
        );
        self.transcript = kinds.into_iter().zip(layouts).collect();
    }

    /// #EXP-1736: list row `ix`'s layout (`None` past the feed rows and
    /// the #FEED-260 synced tail right after them).
    pub(super) fn row_layout(&self, ix: usize) -> Option<&domain::transcript_grouping::TranscriptRowLayout> {
        self.transcript.get(ix).map(|(_, layout)| layout)
    }

    /// #EXP-1736: the layout of the row that starts at feed item `id`.
    pub(super) fn item_layout(&self, id: FeedItemId) -> Option<&domain::transcript_grouping::TranscriptRowLayout> {
        self.row_layout_at.get(&id).and_then(|&ix| self.row_layout(ix))
    }

    /// The synced `sessions` row behind this viewer — what the header names
    /// the session from and gates its Stop on.
    pub(crate) fn session_row(&self) -> Option<&domain::rows::SessionRow> {
        self.row.as_ref()
    }

    /// EXP-760: the team whose issues this feed's `#IDENT` / bare `EXP-1`
    /// tokens resolve against — the session row's own `team_id` (EXP-1294:
    /// every session carries it). `None` before the row syncs. #EXP-2079
    /// (agent-settings.json `assistant.chatTeams`): the session's CHAT TEAMS
    /// key (`crate::chat_teams`): its own team while that is synced, the
    /// turn's teams for the Assistant's conversation. Every list of the chat
    /// reads it (`#` refs and chips, `@` members, `/` prompts, links); what
    /// needs one real team takes the row's own.
    pub(crate) fn ref_team_id(&self, cx: &App) -> Option<String> {
        let row = self.row.as_ref()?;
        row.team_id.as_deref().filter(|id| !id.is_empty())?;
        crate::chat_teams::session_key(row, cx)
    }

    /// EXP-760: the feed's chip resolver — BARE mode, because agents narrate
    /// identifiers without a `#` (`EXP-758`, `exp/EXP-758`). Display-only:
    /// nothing here is stored, so the `#IDENT` interchange contract and the
    /// auto-relations it drives are untouched. `None` (board-less run, team
    /// not synced) leaves every token as plain text.
    ///
    /// EXP-776: built ONCE per frame ([`Self::sync_list`]) over the view's
    /// chip memo; a transcript full of `EXP-nnn` tokens used to build a
    /// fresh resolver per prose body and re-scan the team's issues per token.
    pub(super) fn ref_resolver(&self, cx: &App) -> Option<crate::markdown::RefResolver> {
        self.ref_team_id(cx)
            .map(|team_id| crate::markdown::RefResolver::from_store(team_id).bare(true).memoized(self.chip_cache.clone()))
    }

    /// EXP-760: hang the feed's bare-mode chip resolver (and the in-app
    /// open) on one prose view. A run with no resolvable team leaves its
    /// tokens as plain text. EXP-1188: links route through
    /// THE opener either way (a run or issue on this instance opens in the
    /// app), `~/x` against the run's team.
    pub(super) fn with_issue_chips(
        &self,
        view: crate::markdown::MarkdownView,
        cx: &App,
    ) -> crate::markdown::MarkdownView {
        let view = view.on_open_link(crate::links::link_opener(self.ref_team_id(cx)));
        let view = match self.ref_team_id(cx) {
            Some(team_id) => view.chip_app_links(team_id),
            None => view,
        };
        let Some(resolver) = self.chips.clone() else {
            return view;
        };
        let Some(team_id) = self.ref_team_id(cx) else {
            return view;
        };
        view.resolver(resolver)
            .on_open_issue(move |identifier, window, cx| {
                crate::description_editor::open_issue_by_identifier(
                    &team_id, identifier, window, cx,
                );
            })
    }

    // ── EXP-776: the cached row projection + list sync ─────────────────────

    /// EXP-884 — re-derive every whole-feed projection this view keeps (the
    /// answerable cards, the subagent summaries, the strip lines, the
    /// duplicate edges, the duplicate edges), but ONLY when the feed's
    /// generation moved since the last derivation.
    ///
    /// Called wherever the feed mutates and at the top of every frame. The
    /// first cut recomputed all of these per frame, straight off the run —
    /// six walks over every item, one of them re-parsing every edit's diff —
    /// so a scroll frame on a long transcript cost tens of milliseconds
    /// before a single row was painted. Now a frame in which nothing arrived
    /// pays an integer compare, and a streaming frame pays one walk per
    /// derivation (the diff reads are memoised on top, [`EditMemo`]).
    pub(super) fn refresh_derived(&mut self) {
        let generation = self.feed.generation();
        if self.derived_for == Some(generation) {
            return;
        }
        self.derived_for = Some(generation);
        self.active = self.feed.active_question_ids();
        self.subagents = self.feed.subagents();
        self.queue_waits = crate::session_rows::queue_waits(self.feed.items());
        let now = now_epoch_ms();
        let tasks = self.feed.background_tasks();
        self.background_seen
            .retain(|id, _| tasks.iter().any(|task| task.id == *id));
        for task in tasks {
            self.background_seen.entry(task.id.clone()).or_insert(now);
        }
        self.duplicates = crate::session_rows::duplicate_warnings(self.feed.items());
        self.refresh_test_results();
    }

    /// EXP-1324: parse each settled `execute` row's output for test results
    /// ONCE (a row's entry is kept while its output is the same bytes), so
    /// the render reads a lookup instead of running the regex pass.
    pub(super) fn refresh_test_results(&mut self) {
        let mut cached = std::mem::take(&mut self.test_results);
        self.test_results = self
            .feed
            .items()
            .iter()
            .filter_map(|item| {
                let FeedKind::Tool { tool_kind, settled: true, output: Some(output), .. } = &item.kind
                else {
                    return None;
                };
                if tool_kind.map(|kind| kind.as_str()) != Some("execute") || output.trim().is_empty() {
                    return None;
                }
                let results = match cached.remove(&item.id) {
                    Some((len, results)) if len == output.len() => results,
                    _ => steer::trace::parse_test_results(Some(output)),
                };
                Some((item.id, (output.len(), results)))
            })
            .collect();
    }

    /// EXP-848 — the ONE working predicate (identical on all four clients,
    /// ONE copy per client): the synthetic "Working…" row and the composer's
    /// Stop button both read it.
    ///
    /// `turn_state` is the authority — a LIVE run is working only while the
    /// engine says a turn is in flight, and the slot defaults to `ended`, so
    /// nothing pulses at a run that is merely connected. Everything else is a
    /// veto: an ended row, a question waiting on the reader (the open cards
    /// AND the row's own `needs_input`, FEED-35), a rate-limit wall (a walled
    /// run is stalled, not working) and a compaction (whose strip already says
    /// what is happening).
    ///
    /// Authoritative through the FEED SLOT, never the local engine's
    /// `TurnSignal`: a remote viewer has no engine, and one rule that works
    /// for every `FeedSource` beats two that disagree.
    pub(crate) fn working_now(&self) -> bool {
        is_working(&WorkingFacts {
            empty_feed: self.feed.is_empty(),
            live: self.phase == ViewerPhase::Live,
            row_ended: self.row_ended(),
            turn_working: self.feed.turn_state().is_working(),
            awaiting_input: !self.active.is_empty(),
            needs_input: self.row_needs_input(),
            staging: self.feed.is_staging(),
            blocked: self.rate_limit_wall_showing(chrono::Utc::now().timestamp_millis()),
            compacting: self.feed.compacting().is_some(),
        })
    }

    /// FEED-35: the synced attention flag the HOST wrote — a run parked on a
    /// picker this viewer never received a card for is still waiting.
    pub(super) fn row_needs_input(&self) -> bool {
        self.row.as_ref().is_some_and(|row| row.needs_input)
    }

    /// The view-side bits of one item that move its rendered height — see
    /// [`transcript_rows::row_fingerprint`].
    pub(super) fn item_facets(&self, item: &FeedItem) -> ItemFacets {
        let mut facets = 0;
        if self.expanded_bodies.contains(&item.id) {
            facets |= facet::BODY_EXPANDED;
        }
        // EXP-786: a remote row's wire diff is the same fold as a local
        // row's extras — same card, same "Show more" — and so is a settled
        // row's wire output (EXP-1206: the only output a row ever carries).
        let has_extras = self.extras.has_extras(item.id)
            || matches!(&item.kind, FeedKind::Tool { output: Some(_), .. })
            // EXP-1324: a Reasoning line this run kept the text of opens.
            || matches!(&item.kind, FeedKind::Thought { thought_id, .. }
                if self.extras.thought_text(thought_id).is_some())
            || (self.source.session().is_none()
                && matches!(&item.kind, FeedKind::Tool { diff: Some(_), .. }));
        if has_extras {
            facets |= facet::HAS_EXTRAS;
            if self.expanded_extras.contains(&item.id) {
                facets |= facet::EXTRAS_EXPANDED;
            }
        }
        // EXP-1324: the failed-tests line opens onto the output.
        if item.is_tool() && self.expanded_cards.contains(&item.id) {
            facets |= facet::TESTS_EXPANDED;
        }
        if let Some(key) = answer_key(item) {
            if self.feed.is_answer_locked(&key) {
                facets |= facet::ANSWER_LOCKED;
            }
            // EXP-788: the keyboard highlight moves the promoted option's
            // paint, not its height — but the picked set does move a
            // multi-select's Submit, so both fold in for a clean re-measure.
            if self.pending_card_id() == Some(item.id) {
                facets |= facet::CARD_PENDING;
            }
            if self.picked.get(&key).is_some_and(|picks| !picks.is_empty()) {
                facets |= facet::PICKS_MADE;
            }
            // EXP-820: the inline field adds a row under one option, and a
            // re-opened step unfolds from one line to its whole prompt.
            if self.inline.as_ref().is_some_and(|inline| inline.item == item.id) {
                facets |= facet::INLINE_OPEN;
            }
            if self.editing_card_id() == Some(item.id) {
                facets |= facet::STEP_EDITING;
            }
        }
        facets
    }

    /// Drop the per-row state of feed items the feed has trimmed away.
    ///
    /// The feed drains its oldest items past `FEED_BYTE_CAP`, but every map
    /// keyed off a feed row lives here and hears nothing about it. Cheap in
    /// the common case: the oldest surviving id only moves once the cap is
    /// full (or when a page is prepended — EXP-795: it moves DOWN then, and a
    /// `<=` guard here would have skipped every eviction until the first id
    /// climbed back past the old high-water mark), so this is a single
    /// integer compare per frame until then.
    pub(super) fn prune_dropped_rows(&mut self) {
        let Some(first) = self.feed.items().first().map(|item| item.id) else {
            return;
        };
        if first == self.pruned_before {
            return;
        }
        self.pruned_before = first;
        self.expanded_groups.retain(|id| *id >= first);
        self.expanded_bodies.retain(|id| *id >= first);
        self.expanded_extras.retain(|id| *id >= first);
        // EXP-916: an edited-files card is keyed by its FIRST member, so it
        // is evicted with that row like every other per-row flag.
        self.expanded_cards.retain(|id| *id >= first);
        self.expanded_edit_rows.retain(|id, _| *id >= first);
        // `picked` is keyed by `answer_key`, not by row id, so it has to be
        // retained against the question ids still in the feed. Read them
        // borrow-free (`items()` and `picked` are disjoint fields) and without
        // allocating a set: a transcript holds a handful of question cards.
        let items = self.feed.items();
        self.picked.retain(|key, _| items.iter().any(|item| item.question().is_some_and(|card| card.question_id == *key)));
        self.extras.prune_before(first);
        self.edit_memo.prune_before(first);
    }

    /// EXP-783 — the index of the oldest item the transcript renders.
    ///
    /// The feed keeps the whole run; the window is the newest
    /// [`FEED_WINDOW`] items, moved upward (never downward) by the reader
    /// reaching the top. Anchored on an item ID rather than an index so an
    /// eviction or a replay swap cannot slide it.
    pub(super) fn window_start(&self) -> usize {
        let items = self.feed.items();
        let tail = items.len().saturating_sub(FEED_WINDOW);
        match self.window_from {
            Some(from) => self.feed.position_of(from).min(tail),
            None => tail,
        }
    }

    /// Whether there is anything above the window to pull in: more of the
    /// feed, or (EXP-783) a page of it the device still holds.
    pub(super) fn can_grow_window(&self) -> bool {
        self.window_start() > 0 || self.can_load_earlier()
    }

    /// EXP-783/796 — whether a `history_page` ask could be answered: the
    /// relay said its replay is a tail, no page came back empty, none is in
    /// flight, AND the viewer socket is OPEN right now. A lingering history
    /// room keeps the socket up after the run ended, so the ask still works
    /// there; once the socket closed, nobody is listening and the affordance
    /// hides rather than asking into the void.
    pub(super) fn can_load_earlier(&self) -> bool {
        self.history_truncated
            && !self.history_exhausted
            && self.history_request.is_none()
            && (self.local_history.is_some()
                || self
                    .source
                    .handle()
                    .is_some_and(|handle| handle.is_connected()))
    }

    /// Pull [`FEED_WINDOW_STEP`] more of the run into the window, or — when
    /// the window already reaches the feed's own first row — pin it to the
    /// FRONT and ask the device for the page BELOW it (EXP-783). The pin is
    /// what puts the page inside the window when it lands, without the view
    /// having to notice the arrival (EXP-795).
    pub(super) fn grow_window(&mut self) {
        let start = self.window_start();
        if start > 0 {
            let next = start.saturating_sub(FEED_WINDOW_STEP);
            self.window_from = Some(self.feed.items()[next].id);
            return;
        }
        self.window_from = Some(WINDOW_FROM_START);
        self.request_older_page();
    }

    /// EXP-783 — one `history_page` ask, at most one in flight.
    ///
    /// A viewer that joined a long-running session holds only the relay's
    /// replay TAIL (`truncated` on `activity_synced` is how it knows), and the
    /// pages below it exist only in the device's journal. A feed holding only
    /// LOCAL rows (echoes, synthetic cards) carries no wire sequence to ask
    /// relative to, and cannot be paged.
    pub(super) fn request_older_page(&mut self) {
        if !self.can_load_earlier() {
            return;
        }
        let Some(before) = self.feed.oldest_seq() else {
            self.history_exhausted = true;
            return;
        };
        if before == 0 {
            self.history_exhausted = true;
            return;
        }
        // Large chats: a journal read pages from what it read.
        if let Some(all) = self.local_history.clone() {
            let mut before = before;
            loop {
                let page = journal_page(&all, before, HISTORY_PAGE_LIMIT as usize);
                let Some(&(Some(oldest), _)) = page.first() else {
                    self.history_exhausted = true;
                    return;
                };
                if self.feed.prepend_page(page) > 0 {
                    return;
                }
                // A page of slots and updates only: look further back.
                before = oldest;
            }
        }
        let Some(handle) = self.source.handle() else { return };
        self.history_requests += 1;
        let request_id = format!("p{}", self.history_requests);
        if handle.request_history_page(&request_id, before, HISTORY_PAGE_LIMIT) {
            self.history_request = Some(request_id);
        }
    }

    /// EXP-783 — decide whether the window's top may SLIDE with the stream.
    ///
    /// While the list follows the tail the reader is at the newest rows, so
    /// dropping the oldest window rows as new ones arrive is invisible and
    /// keeps the projection bounded. The moment they scroll up the top is
    /// PINNED: rows vanishing above a reader is exactly the jump this whole
    /// change exists to avoid. Returning to the bottom releases the pin, and
    /// the window falls back to the newest [`FEED_WINDOW`] items.
    pub(super) fn reanchor_window(&mut self) {
        if self.chat.following() {
            self.window_from = None;
            return;
        }
        if self.window_from.is_some() {
            return;
        }
        let start = self.window_start();
        if start > 0 {
            self.window_from = Some(self.feed.items()[start].id);
        }
    }

    /// Refresh the cached projection and tell the list what changed.
    ///
    /// Runs at the top of EVERY frame over the WINDOW (EXP-783), never over
    /// the run: a single site cannot miss a mutation the way per-event
    /// bookkeeping could, and the window is what keeps that affordable on a
    /// 50k-event transcript. The diff against last frame's keys
    /// ([`plan_list_sync`]) becomes splices (rows came or went) and remeasures
    /// (a row's content moved); the list re-renders every VISIBLE row each
    /// layout regardless, so a streaming row growing on screen needs nothing
    /// more than the notify that got us here.
    ///
    /// Every row in the window is re-fingerprinted every frame, on purpose
    /// (EXP-795). The first cut memoised fingerprints by row id behind an
    /// epoch hash of the view's facet state plus a dirty list from the feed —
    /// and missed one input (the answer lock, which is feed state the epoch
    /// never covered), so a card answered below the recomputed tail kept its
    /// unlocked height. A window of [`FEED_WINDOW`] items hashes in ~60µs a
    /// frame (release, 1000 rows of narration and tool calls), about what
    /// maintaining the memo's own maps cost, and a missed invalidation here
    /// is a wrong row height rather than a crash: exactly the class of bug
    /// not worth a cache to earn.
    pub(super) fn sync_list(&mut self, cx: &mut gpui::Context<Self>) {
        // #PERF-4: each stage its own span, so a hang inside this view's
        // render names the stage (it read `render(SteerSessionView)` alone).
        let _span = tracing::trace_span!("steer.sync_list").entered();
        {
            let _span = tracing::trace_span!("steer.derive").entered();
            self.refresh_derived();
        }
        self.reanchor_window();
        if std::mem::take(&mut self.extend_window) {
            self.grow_window();
            // #EXP-1380 (chats.json WINDOW): Load earlier widens the chat's
            // synced page too (its older cards anchor in the older rows).
            crate::chat_window::load_earlier(&self.session_id, cx);
        }
        let start = self.window_start();
        // EXP-783: reuse the buffer — a 1500-row `Vec<FeedRowSpec>` per frame
        // is an allocation the projection does not need.
        // EXP-789: a focused subagent tab projects ONLY that subagent's rows
        // (web `AgentConversation`); Main is the grouped transcript.
        let focus = self.active_subagent();
        // #EXP-1943: the calls under this session and their report relays.
        self.call_fold = if focus.is_none() {
            CallFold::new(crate::session_data::call_children_of(&self.session_id, cx), self.feed.items())
        } else {
            CallFold::default()
        };
        // EXP-850 §3: the lane projection needs them too — a workflow call is
        // its own card inside a lane exactly as it is in the main transcript.
        // Large chats: the projection is a pure function of the feed, the
        // window and the tab, so a frame that moved none of them (a scroll
        // step, a hover, a tick) keeps last frame's rows instead of walking
        // (and regex-matching) every row of the window again.
        let projection_key = (self.feed_epoch, self.feed.generation(), start, focus.clone());
        let project = self.projection_key.as_ref() != Some(&projection_key);
        if project {
            let _span = tracing::trace_span!("steer.project_rows").entered();
            self.project_rows(start, focus.as_deref());
            self.projection_key = Some(projection_key);
        }
        // S-3 (dock.json): the relay's waiting card stays inline, answerable
        // in place; it is never a DockCard any more.
        // EXP-850 §12: the per-turn file cards are derived state now
        // (EXP-884, [`Self::refresh_derived`] above).
        self.prune_dropped_rows();
        // Session 58cb32df: the conversation's own cards beside the relay rows.
        {
            let _span = tracing::trace_span!("steer.conversation_cards").entered();
            self.refresh_conversation_cards(focus.is_none(), cx);
            // #EXP-2741: a forwarded plan / question = THE origin card.
            self.refresh_relay_asks(focus.is_none(), cx);
        }
        // #FEED-237: the viewer's own pending bubbles under the transcript.
        {
            let _span = tracing::trace_span!("steer.own_tail").entered();
            self.refresh_own_tail(focus.is_none(), cx);
        }
        // #FEED-260: a not-live feed's synced tail, and the offline line.
        {
            let _span = tracing::trace_span!("steer.synced_tail").entered();
            self.refresh_synced_tail(focus.is_none(), cx);
            // #EXP-2119: a held own row (HANDOFF) the tail draws is the
            // tail's, in its place among the agent's lines: never twice.
            without_synced(&mut self.own_tail, &self.synced_tail);
            self.offline_line = self.offline_line_label(focus.is_none(), cx);
        }
        // #EXP-1736: who sent each row (the bubbles, the avatars, the gaps);
        // the origin only when the main transcript's window holds the feed's
        // first row (nothing above it, no device page left to load).
        let from_start =
            focus.is_none() && start == 0 && (!self.history_truncated || self.history_exhausted);
        // Large chats: the grouping re-derives when the rows or what it
        // reads off the store (titles, agents, sessions) moved.
        let layout_key = {
            use std::hash::{Hash as _, Hasher as _};
            let mut hasher = std::hash::DefaultHasher::new();
            (self.feed_epoch, self.feed.generation(), start, focus.as_deref(), from_start).hash(&mut hasher);
            // #FEED-260: the synced tail is grouped with the feed's rows.
            self.synced_tail.hash(&mut hasher);
            crate::markdown::store_revision(cx).hash(&mut hasher);
            sync::Store::try_global(cx).map(|store| store.collections().agents.read(cx).revision()).hash(&mut hasher);
            format!("{:?}", self.transcript_origin).hash(&mut hasher);
            self.call_fold.calls.iter().map(|call| &call.id).collect::<Vec<_>>().hash(&mut hasher);
            hasher.finish()
        };
        if project || self.layout_key != Some(layout_key) {
            let _span = tracing::trace_span!("steer.transcript_layout").entered();
            self.refresh_transcript_layout(from_start, cx);
            self.layout_key = Some(layout_key);
        }
        let _span = tracing::trace_span!("steer.list_keys").entered();
        self.sync_list_keys(focus, cx);
    }

    /// The window's rows off the feed (`start` on, or the focused
    /// subagent's), settled: workflow agents folded into their cards, an
    /// unanswered card last, the orphan cards, the silent rows dropped.
    pub(super) fn project_rows(&mut self, start: usize, focus: Option<&str>) {
        let held = self.feed.workflow_ids();
        match focus {
            Some(subagent_id) => {
                steer::feed::group_subagent_row_specs_into(self.feed.items(), start, subagent_id, &held, &mut self.rows)
            }
            None => {
                self.rows.clear();
                self.feed.row_specs_from_into(start, &mut self.rows);
            }
        }
        // EXP-850 §3/§4: a workflow's agents are the CARD's rows, never loose
        // ones, and §9 floats an unanswered card under everything that
        // followed it. Both are pure ([`crate::session_rows`]) and both run
        // on the projection, so the list diff sees one settled order.
        if focus.is_none() {
            crate::session_rows::hide_workflow_agent_rows(&mut self.rows, self.feed.items(), &held);
            crate::session_rows::pending_last(&mut self.rows, self.feed.items());
            // §3: a card whose `Workflow` row is outside the window (or gone
            // with the feed's trim) still renders — at the tail, never lost.
            self.orphan_workflows =
                crate::session_rows::orphan_workflow_ids(&self.rows, self.feed.items(), &held);
        } else {
            self.orphan_workflows.clear();
        }
        // #EXP-1772 (transcript-grouping.json): a system input is THE marker
        // only above the agent's reply to it, a blank agent turn draws
        // nothing; both leave the projection before the grouping sees it.
        // #EXP-1873: a quiet check-in (or a run of them) = ONE marker line.
        self.check_ins.clear();
        if focus.is_none() {
            self.check_ins = drop_silent_rows(&mut self.rows, self.feed.items(), &self.feed.workflow_ids());
        }
    }

    /// [`Self::sync_list`]'s second half: the rows' keys (re-fingerprinted
    /// every frame, EXP-795) diffed into the list.
    pub(super) fn sync_list_keys(&mut self, focus: Option<String>, cx: &mut gpui::Context<Self>) {
        // The "Working…" line belongs to the main transcript — a subagent's
        // tab has its own running spinner in the strip.
        self.working = focus.is_none() && self.working_now();
        self.chips = self.ref_resolver(cx);
        let items = self.feed.items();
        let mut keys: Vec<RowKey> = Vec::with_capacity(self.rows.len() + 1);
        let mut synthetic: Vec<String> = Vec::new();
        for (ix, spec) in self.rows.iter().enumerate() {
            let id = spec.id();
            let fingerprint = transcript_rows::row_fingerprint(
                spec,
                items,
                self.expanded_groups.contains(&id),
                |item| self.item_facets(item),
            );
            // EXP-787: the ladder gap is chosen from the PREVIOUS row, so it
            // moves this row's height without its own content changing.
            let fingerprint =
                transcript_rows::fold_gap(fingerprint, f32::from(self.row_gap(ix)));
            // EXP-850: a row can grow a workflow card (§3) or a file card
            // (§12) whose height moves without the row's own content moving —
            // the card's state is part of the row's measure.
            let fingerprint = transcript_rows::fold_extra(fingerprint, self.row_extra(spec, cx));
            // #EXP-1736: the sender's avatar / name moves the row's height.
            let fingerprint = transcript_rows::fold_extra(
                fingerprint,
                self.row_layout(ix).map_or(0, crate::session_chat::layout_fingerprint),
            );
            // #LOGS-10: the head cards are rows of their own above the
            // first; the first row's gap moves with them.
            let fingerprint = match ix {
                0 if !self.conv_head().is_empty() => transcript_rows::fold_extra(fingerprint, 1),
                _ => fingerprint,
            };
            // #EXP-1873: the schedule line's ticks are its label.
            let fingerprint = match self.check_ins.get(&id) {
                Some(ticks) => transcript_rows::fold_extra(fingerprint, ticks.len() as u64 + 2),
                None => fingerprint,
            };
            // #EXP-1943: a call card's words (its ticking timer, its caption).
            let fingerprint = if self.call_fold.is_call_report(id) {
                transcript_rows::fold_extra(fingerprint, self.call_fold.fingerprint(id, crate::session_data::now_ms()))
            } else {
                fingerprint
            };
            // #EXP-2071: an Express row's block views land and grow after
            // its text (their revision is part of its measure).
            // #EXP-2074: on every lane (a subagent's tab too), its finality
            // with it (a final row's unclosed block draws THE marker).
            let fingerprint = match spec {
                FeedRowSpec::Single { item, .. } => match items.get(*item) {
                    Some(feed_item) => match &feed_item.kind {
                        FeedKind::Narration { text, .. } => {
                            let extra = crate::express_view::row_extra(text, cx);
                            let extra = if extra == 0 { 0 } else { extra << 1 | u64::from(self.narration_final(feed_item.id)) };
                            transcript_rows::fold_extra(fingerprint, extra)
                        }
                        _ => fingerprint,
                    },
                    None => fingerprint,
                },
                _ => fingerprint,
            };
            keys.push(RowKey { id, fingerprint });
        }
        // The synthetic rows share the ids between ORPHAN_ROW_BASE and the
        // working row's: whatever does not fit is dropped (keys and paint
        // read the same truncated lists).
        // #FEED-260: the synced tail first, right after the feed's last row
        // (it continues the feed's grouping), then the rest.
        self.synced_tail.truncate(SYNTHETIC_ROWS);
        let synced = self.synced_tail.len();
        for (ix, row) in self.synced_tail.iter().enumerate() {
            let Some(row_id) = synthetic_row_id(ix) else { break };
            let at = self.rows.len() + ix;
            let mut fingerprint = {
                use std::hash::{Hash as _, Hasher as _};
                let mut hasher = std::hash::DefaultHasher::new();
                row.hash(&mut hasher);
                hasher.finish()
            };
            fingerprint = transcript_rows::fold_gap(fingerprint, f32::from(self.row_gap(at)));
            fingerprint = transcript_rows::fold_extra(
                fingerprint,
                self.row_layout(at).map_or(0, crate::session_chat::layout_fingerprint),
            );
            if row.agent {
                fingerprint = transcript_rows::fold_extra(fingerprint, crate::express_view::row_extra(&row.text, cx));
            }
            keys.push(RowKey { id: row_id, fingerprint });
            synthetic.push(synthetic_key("s", &row.id));
        }
        self.orphan_workflows.truncate(SYNTHETIC_ROWS - synced);
        if self.rows.is_empty() {
            self.conv_unanchored.truncate(SYNTHETIC_ROWS - synced - self.orphan_workflows.len());
        }
        let room = SYNTHETIC_ROWS
            - synced
            - self.orphan_workflows.len()
            - if self.rows.is_empty() { self.conv_unanchored.len() } else { 0 };
        self.conv_open.truncate(room);
        let room = room - self.conv_open.len();
        self.conv_trailing.truncate(room);
        // §3: the orphan cards, in feed order, keyed above every feed id and
        // below the working row's so the list sync keeps its ascending order.
        for (ix, id) in self.orphan_workflows.iter().enumerate() {
            let Some(row_id) = synthetic_row_id(synced + ix) else { break };
            let gap = f32::from(self.row_gap(self.rows.len() + synced + ix));
            let fingerprint = transcript_rows::fold_gap(orphan_fingerprint(id), gap);
            let workflow = self.feed.workflow_for(id);
            let fingerprint = transcript_rows::fold_extra(
                fingerprint,
                workflow.map_or(0, |workflow| {
                    (workflow.agents.len() as u64) << 32
                        | (workflow.done_agents() as u64) << 16
                        | (self.open_work_folds.contains(&workflow.id) as u64) << 8
                        | workflow.status as u64
                }),
            );
            keys.push(RowKey { id: row_id, fingerprint });
            synthetic.push(synthetic_key("w", id));
        }
        // Session 58cb32df: with no row to sit above, the unanchored cards are
        // rows of their own, keyed right after the orphan cards and below
        // the working row.
        for (ix, &card) in self.conv_tail().iter().enumerate() {
            let Some(row_id) = synthetic_row_id(synced + self.orphan_workflows.len() + ix) else { break };
            let at = self.rows.len() + synced + self.orphan_workflows.len() + ix;
            let gap = f32::from(self.row_gap(at));
            let fingerprint = transcript_rows::fold_gap(self.conv_prints.get(card).copied().unwrap_or_default(), gap);
            keys.push(RowKey { id: row_id, fingerprint });
            synthetic.push(match self.conv_cards.get(card) {
                Some(row) => synthetic_key("c", row.id()),
                None => synthetic_key("c", &card.to_string()),
            });
        }
        // #FEED-237: the own bubbles, keyed after the trailing cards.
        let before_own = synced + self.orphan_workflows.len() + self.conv_tail().len();
        self.own_tail.truncate(SYNTHETIC_ROWS.saturating_sub(before_own));
        for (ix, bubble) in self.own_tail.iter().enumerate() {
            let Some(row_id) = synthetic_row_id(before_own + ix) else { break };
            let gap = f32::from(self.row_gap(self.rows.len() + before_own + ix));
            let fingerprint = transcript_rows::fold_gap(own_bubble_fingerprint(bubble), gap);
            keys.push(RowKey { id: row_id, fingerprint });
            synthetic.push(synthetic_key("o", &bubble.key));
        }
        // #FEED-260 (OFFLINE LINE): THE inline marker ends the transcript.
        let before_line = before_own + self.own_tail.len();
        if self.offline_line.is_some() && synthetic_row_id(before_line).is_none() {
            self.offline_line = None;
        }
        if let (Some(label), Some(row_id)) = (self.offline_line.as_ref(), synthetic_row_id(before_line)) {
            use std::hash::{Hash as _, Hasher as _};
            let mut hasher = std::hash::DefaultHasher::new();
            ("offline-line", label).hash(&mut hasher);
            let gap = f32::from(self.row_gap(self.rows.len() + before_line));
            keys.push(RowKey { id: row_id, fingerprint: transcript_rows::fold_gap(hasher.finish(), gap) });
            synthetic.push(synthetic_key("l", "offline"));
        }
        if self.working {
            let gap = f32::from(self.row_gap(self.rows.len() + before_line + usize::from(self.offline_line.is_some())));
            // EXP-850 §5: the working row's text is no longer a constant (a
            // verb, a ticking duration, a workflow's caption), so its
            // fingerprint folds in what it will say.
            let caption = self.working_caption();
            keys.push(RowKey {
                fingerprint: transcript_rows::fold_extra(
                    transcript_rows::fold_gap(RowKey::WORKING.fingerprint, gap),
                    caption.len() as u64,
                ),
                ..RowKey::WORKING
            });
        }
        let ops = plan_list_sync(&self.row_keys, &keys);
        if ops.is_empty() && synthetic == self.synthetic_keys {
            return;
        }
        // #EXP-1383 FOLLOW: an arrival keeps a reader inside the slack on
        // the tail (the chats' rule).
        let arrival = ops
            .iter()
            .any(|op| matches!(op, ListOp::Splice { range, count } if *count > 0 && range.start > 0));
        if arrival {
            // #EXP-2520: the rows that were not there (the Working row is
            // no message).
            // A synthetic row counts by its own key, never its position.
            let before: std::collections::HashSet<FeedItemId> = self.row_keys.iter().map(|key| key.id).collect();
            let added = keys[..self.rows.len().min(keys.len())].iter().filter(|key| !before.contains(&key.id)).count()
                + synthetic.iter().filter(|key| !self.synthetic_keys.contains(key)).count();
            self.chat.arrival(added as u32, cx);
        }
        // #EXP-2630: only host rows' content moved (a workflow card's
        // progress, the working row's caption): those lay out again, the
        // document's rows stand (no whole push per progress event).
        if !self.chat.dirty && synthetic == self.synthetic_keys {
            if let Some(rows) = self.host_only_remeasures(&ops, &keys) {
                self.row_keys = keys;
                self.chat.refresh_host_rows(rows, cx);
                return;
            }
        }
        // #EDE-65 lane O: the Chat tab's document takes the rows on this
        // frame ([`Self::sync_chat`]): a changed host row lays out again.
        self.row_keys = keys;
        self.synthetic_keys = synthetic;
        self.chat.dirty = true;
    }

    /// #EXP-2630: when `ops` only remeasure rows that are (and stay) the
    /// document's host rows, those rows with their new fingerprints; `None`
    /// = the document's rows move (a splice, a bubble's text, a row that
    /// may turn from a bubble into a host row or back).
    fn host_only_remeasures(&self, ops: &[ListOp], keys: &[RowKey]) -> Option<Vec<(String, crate::chat_tab_transcript::HostRow)>> {
        use crate::chat_tab_transcript::{host_id, HostRow};
        let items = self.feed.items();
        let synced = self.rows.len()..self.rows.len() + self.synced_tail.len();
        let mut rows = Vec::new();
        for op in ops {
            let ListOp::Remeasure(range) = op else { return None };
            for ix in range.clone() {
                let key = keys.get(ix)?;
                // A synced tail row is a bubble; a feed row of prose may be
                // one (or turn into one).
                if synced.contains(&ix) {
                    return None;
                }
                if let Some(FeedRowSpec::Single { item, .. }) = self.rows.get(ix) {
                    if matches!(items.get(*item).map(|item| &item.kind), Some(FeedKind::Narration { .. } | FeedKind::UserMessage { .. })) {
                        return None;
                    }
                }
                let id = host_id(&self.doc_row_key(ix));
                if !self.chat.is_host_row(&id) {
                    return None;
                }
                rows.push((id, HostRow::List { ix, fingerprint: key.fingerprint }));
            }
        }
        Some(rows)
    }

    /// #EDE-65 lane O: the transcript's rows into the Chat tab's document
    /// ([`crate::chat_tab_transcript`]): a person's plain prompt and the
    /// agent's narration as its bubbles, every other row the view's own
    /// (a host row); then the rows the document is about to lay out
    /// measured ahead of it, THE Dock's band under the newest row, and the
    /// scroll this frame asks for. Returns the extent it read.
    pub(super) fn sync_chat(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> Option<(f32, f32, f32)> {
        use crate::chat_tab_transcript::{chat_row, host_id, ChatPush, HostRow, RowContent, RowFacts, SENDER_ICON};
        if self.chat.view().is_none() {
            let team_id = self.ref_team_id(cx);
            self.chat.mount(cx.weak_entity(), team_id, window, cx);
        }
        let revision = crate::markdown::store_revision(cx);
        // #VAPP-258: the live reply (the run's last item, a narration, while
        // live) streams, as `render_narration` did.
        let streaming = self.streaming_row().filter(|&ix| ix < self.row_keys.len()).map(|ix| self.doc_row_key(ix));
        // #EDE-129: find in chat's marks (a moved stop pushes the bubbles).
        let find = self.find_frame(cx);
        let rows_moved = self.chat.dirty || self.chat.streaming_key() != streaming.as_deref() || self.chat.find_moved(find.as_ref());
        let chips_moved = self.chat.revision() != revision;
        if rows_moved || (chips_moved && self.chat_cycle.ready(cx, |view| &mut view.chat_cycle)) {
            let _span = tracing::trace_span!("steer.chat_push").entered();
            let started = std::time::Instant::now();
            let items = self.feed.items();
            let agent = self.agent();
            let mut rows = Vec::with_capacity(self.row_keys.len());
            let mut host_rows = HashMap::new();
            let mut senders = HashMap::new();
            // #LOGS-10: the head cards, each a row of the document's window
            // (never all of them inside the first row).
            for &card in self.conv_head() {
                let Some(row) = self.conv_cards.get(card) else { continue };
                let key = head_card_key(row.id());
                host_rows.insert(host_id(&key), HostRow::Card { index: card, fingerprint: self.conv_prints.get(card).copied().unwrap_or_default() });
                rows.push(uicore_model::chat::ChatRowInput::Host { id: key });
            }
            for (ix, key) in self.row_keys.iter().enumerate() {
                let spec = self.rows.get(ix);
                // #FEED-260: a synced tail row is the agent's narration or a
                // person's prompt, as the feed's own.
                let synced = ix.checked_sub(self.rows.len()).and_then(|index| self.synced_tail.get(index));
                let content = match spec {
                    None => match synced {
                        Some(row) if row.agent => RowContent::Narration(&row.text),
                        Some(row) => RowContent::Prompt(&row.text),
                        None => RowContent::Other,
                    },
                    // #EXP-1943: a call's report relay = its card (the IDE's row).
                    Some(FeedRowSpec::Single { item, .. })
                        if items.get(*item).is_some_and(|item| self.call_fold.is_call_report(item.id)) =>
                    {
                        RowContent::Other
                    }
                    Some(FeedRowSpec::Single { item, .. }) => match items.get(*item).map(|item| &item.kind) {
                        Some(FeedKind::Narration { text, .. }) => RowContent::Narration(text),
                        Some(FeedKind::UserMessage { text, .. })
                            if domain::chats::command_divider(text).is_none() && parse_command(text, agent).is_none() =>
                        {
                            RowContent::Prompt(text)
                        }
                        _ => RowContent::Other,
                    },
                    _ => RowContent::Other,
                };
                // Session 58cb32df: the conversation cards a row's calls
                // posted (and the head cards over the first row) are the
                // view's to paint beside it.
                let cards = spec.is_some_and(|spec| {
                    (ix == 0 && !self.conv_head().is_empty())
                        || spec
                            .item_indices()
                            .iter()
                            .filter_map(|&index| items.get(index))
                            .any(|item| self.conv_anchors.get(&item.id).is_some_and(|cards| !cards.is_empty()))
                });
                let row_key = self.doc_row_key(ix);
                let layout = (spec.is_some() || synced.is_some()).then(|| self.row_layout(ix)).flatten();
                let at = match spec {
                    None => synced.and_then(|row| row.at),
                    Some(FeedRowSpec::Single { item, .. }) => match items.get(*item).map(|item| &item.kind) {
                        Some(FeedKind::UserMessage { at, .. } | FeedKind::Narration { at, .. }) => *at,
                        _ => None,
                    },
                    _ => None,
                };
                // #EXP-2741: a relay drawing THE origin card is the IDE's row.
                let ask_card = match spec {
                    Some(FeedRowSpec::Single { item, .. }) => items.get(*item).is_some_and(|item| self.relay_asks.contains_key(&item.id)),
                    _ => false,
                };
                let row = chat_row(&RowFacts { key: &row_key, content, layout, gap: f32::from(self.row_gap(ix)), cards, at, ask_card });
                match &row {
                    uicore_model::chat::ChatRowInput::Host { .. } => {
                        host_rows.insert(host_id(&row_key), HostRow::List { ix, fingerprint: key.fingerprint });
                    }
                    uicore_model::chat::ChatRowInput::Message { group: Some(group), .. } if group.avatar.is_some() => {
                        if let Some(sender) = layout.and_then(|layout| layout.sender.clone()) {
                            senders.insert(format!("{SENDER_ICON}{row_key}"), (sender, None));
                        }
                    }
                    _ => {}
                }
                rows.push(row);
            }
            // A member's picture loads where the app is mutable.
            for (sender, image) in senders.values_mut() {
                *image = crate::session_chat::sender_image(sender, cx);
            }
            let team_id = self.ref_team_id(cx);
            let resolver = self.chips.clone().filter(|_| team_id.is_some());
            let on_open_issue: Option<crate::markdown::Callback> = match (&resolver, team_id.clone()) {
                (Some(_), Some(team_id)) => Some(std::rc::Rc::new(move |identifier: &str, window: &mut Window, cx: &mut App| {
                    crate::description_editor::open_issue_by_identifier(&team_id, identifier, window, cx);
                })),
                _ => None,
            };
            let prose = crate::markdown::DocumentProse {
                resolver,
                images: Some(self.images.clone()),
                on_open_issue,
                on_open_link: Some(std::rc::Rc::new(crate::links::link_opener(team_id.clone()))),
                chip_team: team_id,
            };
            let push = ChatPush { session_id: self.session_id.clone(), prose, host_rows, senders, streaming, find };
            // The new and changed host rows measure where the document is
            // about to paint them (`host_leaf_prepaint`), in this frame.
            self.chat.push(rows, push, cx);
            self.chat_cycle.ran(started.elapsed(), cx.background_executor().now());
        }
        // N-12 / #EXP-1782: the transcript ends at THE Dock band's top edge
        // (the band is a flow child under it), so the last row clears it by
        // the gap alone; a band that grows shrinks the viewport and the
        // following list holds its newest row.
        self.chat.set_tail(crate::dock::DOCK_GAP, cx);
        // DEEP LINKS: the pending jump steps before the scroll is applied.
        if let Some((id, at)) = self.deep_link.clone() {
            self.chat.note_layout();
            if self.deep_link_tick(&id, at.elapsed(), cx) {
                self.deep_link = None;
            }
        }
        self.chat.sync_scroll(cx)
    }

    /// #VAPP-258: the list row of the reply being written: the run's last
    /// item when it is a narration and the run is live.
    pub(super) fn streaming_row(&self) -> Option<usize> {
        if self.phase != ViewerPhase::Live {
            return None;
        }
        let items = self.feed.items();
        let last = items.len().checked_sub(1)?;
        if !matches!(items[last].kind, FeedKind::Narration { .. }) {
            return None;
        }
        self.rows.iter().rposition(|spec| matches!(spec, FeedRowSpec::Single { item, .. } if *item == last))
    }

    /// #EXP-2071 / #EXP-2074 (chat-express.json): whether feed narration
    /// `id` is FINAL ([`narration_is_final`] over this view's feed; a view
    /// that is not live, or a turn that is not working, holds only final
    /// rows).
    pub(super) fn narration_final(&self, id: FeedItemId) -> bool {
        let streaming_turn = self.phase == ViewerPhase::Live && self.feed.turn_state().is_working();
        narration_is_final(self.feed.items(), id, streaming_turn)
    }

    /// #EDE-65 lane O: the Chat tab's transcript document (tests, the
    /// pictures).
    pub(crate) fn chat_document(&self) -> Option<&Entity<eui_gpui::view::SurfaceView>> {
        self.chat.view()
    }

    /// Bench and guard aid: `(feed items held, rows projected)`.
    #[cfg(test)]
    pub(crate) fn bench_counts(&self) -> (usize, usize) {
        (self.feed.items().len(), self.rows.len())
    }

    /// #EDE-65 lane O: the transcript's host rows (tests).
    #[cfg(test)]
    pub(crate) fn chat_transcript(&self) -> &crate::chat_tab_transcript::ChatTranscript {
        &self.chat
    }

    /// Test aid: the transcript, to press its jump.
    #[cfg(test)]
    pub(crate) fn chat_transcript_mut_for_test(&mut self) -> &mut crate::chat_tab_transcript::ChatTranscript {
        &mut self.chat
    }

    /// EXP-1259 (DEV-ONLY): `EXP_DEV_SCROLL_TO=script-card` parks the
    /// transcript on its first code-mode Script card instead of on the tail,
    /// so the `script-card` capture has the card in frame. EXP-1558: then
    /// CENTRES it in the viewport (which runs under the Dock, as web's
    /// scroller does), the frame web's `centreCard` recipe photographs.
    /// Re-applied only while that row's index moves (the replay still
    /// landing rows above it), so a wheel is never fought.
    pub(super) fn dev_scroll_to_script_card(&mut self, window: &mut Window) {
        let Some(target) = crate::screens::dev_scroll_to() else {
            return;
        };
        if !matches!(target, "script-card" | "work-card" | "comment-call-card") {
            return;
        }
        let items = self.feed.items();
        let script_row = self.rows.iter().position(|spec| {
            spec.item_indices().iter().any(|&ix| {
                let Some(item) = items.get(ix) else { return false };
                match target {
                    // EXP-1324: the workflow's Work card rides its tool row.
                    "work-card" => self.workflow_of(item).is_some(),
                    // #EXP-1553: the comment card = a settled comments_create
                    // tool row (the gate `render_comment_call` draws on).
                    "comment-call-card" => matches!(
                        &item.kind,
                        FeedKind::Tool { name, settled: true, failed: false, .. }
                            if steer::exp_tool_row(name) == Some(COMMENTS_CREATE_ROW)
                    ),
                    _ => matches!(
                        &item.kind,
                        FeedKind::Tool { name, .. } if steer::script_card::is_script_tool(name)
                    ),
                }
            })
        });
        let Some(row) = script_row else {
            return;
        };
        if self.dev_scrolled_to == Some(row) {
            return;
        }
        // #EXP-2297: the capture shows the Edited file row's patch opened
        // (web's recipe opens it too).
        if target == "script-card" {
            let opened = self.rows[row].item_indices().iter().find_map(|&ix| {
                let item = items.get(ix)?;
                let (input, _, _) = super::row_helpers::script_card_input(item);
                let card = steer::script_card::script_card(&input);
                let path = card.groups.iter().find_map(|group| group.files.first())?.path.clone();
                Some((item.id, path))
            });
            if let Some((id, path)) = opened {
                self.expanded_edit_rows.entry(id).or_default().insert(path);
            }
        }
        // EXP-1558: the parked row centred in the viewport (#EDE-65 lane O:
        // the document centres it in one step).
        self.dev_scrolled_to = Some(row);
        self.dev_centred = true;
        self.chat.reveal(row, "center");
        window.request_animation_frame();
    }

    /// EXP-1558 (DEV-ONLY, `EXP_DEV_COMPOSER_TEXT`): type the capture's
    /// text into this composer once its row (the team's prompts) has synced:
    /// `/` opens the `/` menu (the `session-slash-menu` capture, web's
    /// `typeSlashInSessionComposer`). Called by this view's render and by a
    /// chat screen hosting it as THE root composer.
    pub(crate) fn dev_type_composer_text(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        // #EDE-65 lane T: and once the chat document's Composer is mounted,
        // so its field (the one drawn) takes the focus and shows the caret,
        // never the hidden draft state behind it.
        if !self.row.as_ref().is_some_and(|row| row.team_id.is_some())
            || !crate::navigation::shapes_ready(cx)
            || self.composer_doc.field_focus(cx).is_none()
        {
            return;
        }
        if let Some(text) = crate::screens::take_dev_composer_text() {
            // Typed through the drawn field (a keystroke's path): its change
            // brings the draft, and the menus, back to this view.
            if !self.composer_doc.dev_type(&text, window, cx) {
                self.input.update(cx, |state, cx| state.set_value(text, window, cx));
                self.input.read(cx).focus_handle(cx).focus(window, cx);
            }
            self.refresh_slash(cx);
            cx.notify();
        }
    }

    /// Whether the run is over — a merged/ended session offers no Merge
    /// (web/iOS `canMerge` gate their pill on the same liveness).
    pub(crate) fn session_over(&self) -> bool {
        self.row_ended() || matches!(self.phase, ViewerPhase::Ended { .. })
    }

    /// The tab closed (the row ended, the user signed out, the window closed).
    ///
    /// EXP-746: this drops the FEED, never the run. A local engine keeps
    /// working when its tab goes away — killing an agent because a tab closed
    /// is exactly the surprise the header's kill affordance exists to avoid.
    pub(crate) fn shutdown(&mut self) {
        // EXP-724: nothing is coming to close an open compaction strip once
        // the socket is gone.
        self.feed.clear_compaction();
        if let Some(handle) = self.source.handle() {
            handle.note_session_ended();
            handle.shutdown();
        }
    }
}
