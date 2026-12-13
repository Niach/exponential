//! The composer: conversation cards, slash commands, the derived rows, send and stop.

use super::*;

impl SteerSessionView {
    // ── Composer ───────────────────────────────────────────────────────────

    /// EXP-1294: a draft goes out whenever the reader may message the
    /// session — the database is the bus, so no live socket is needed, and a
    /// message to an idle (or ended) session resumes (continues) it.
    pub(super) fn can_send(&self, cx: &App) -> bool {
        let has_content =
            !self.input.read(cx).value().trim().is_empty() || !self.pending_images.is_empty();
        // #EXP-2370: the week used up on the Exponential AI account walls Send
        // (#EXP-2369: so do the hours of the session's cloud device).
        !self.sending && self.may_message && has_content && !self.send_walled(cx)
    }

    /// #EXP-2369 (cloud-device.json `sessionAlert.sendDisabled`): the dock's
    /// limit Alert shows (weekly or cloud), Send is walled; Stop still stops.
    pub(crate) fn send_walled(&self, cx: &App) -> bool {
        let device_id = self.session_row().and_then(|row| row.device_id.as_deref());
        crate::cloud_device::session_send_disabled(&self.session_id, device_id, cx)
    }

    /// Whether the run can still take input at all: a live row, not a
    /// replay or journal. EXP-746: a replay is a transcript — there is
    /// nothing to type at. The composer AND the queue strip both hang off
    /// this; only the composer additionally yields to a pending card.
    pub(super) fn run_open(&self) -> bool {
        !(self.source.read_only()
            || self.row_ended()
            || matches!(self.phase, ViewerPhase::Ended { .. }))
    }

    /// Whether the reader may message this session at all (the chat's
    /// ask dock gate: a reader who may not reply keeps the cards inline).
    pub(crate) fn may_message(&self) -> bool {
        self.may_message
    }

    /// N-12: THE composer never yields its slot (dock.json): it shows
    /// whenever the reader may message the session.
    pub(super) fn composer_visible(&self) -> bool {
        self.may_message
    }

    /// Session 58cb32df (chats.json, FEED-140): the conversation's cards the
    /// relay feed does not paint (web `AgentSessionView`'s tool cards + its
    /// surface cards): every TOOL-posted plan / question card (waiting ones
    /// stay inline beside THE Dock; answered ones closed; a superseded plan
    /// collapsed) and every surface card, anchored after the settled call
    /// that posted it. An engine ask is the feed's own Question row (never
    /// duplicated). Never on a root's host (its chat paints the tree) nor
    /// on a subagent tab.
    pub(super) fn refresh_conversation_cards(&mut self, main: bool, cx: &mut gpui::Context<Self>) {
        // #NEW-146: the posted elicitation cards (memoised per change of
        // the session's messages).
        self.elicitation_cards = main.then(|| crate::session_data::elicitation_cards(&self.session_id, cx));
        if !main {
            self.own_asks.clear();
            self.conv_base = 0;
            self.conv_cards.clear();
            self.conv_prints.clear();
            self.conv_anchors.clear();
            self.conv_unanchored.clear();
            self.conv_open.clear();
            self.tree_suggestions.clear();
            self.conv_trailing.clear();
            self.conv_memo = None;
            return;
        }
        // EXP-1398 (ask-dock.json `sessionCardsCases`): THE card set ×4.
        // #LOGS-7: the cards and the tree's suggestions are derived once per
        // store change (`session_data`'s memos), never per frame; a frame
        // whose inputs did not move keeps what the last one derived.
        let memo_span = tracing::trace_span!("cards.memo").entered();
        let cards = crate::session_data::conversation_cards(&self.session_id, cx);
        let suggestions = self
            .tree_scope
            .then(|| crate::session_data::tree_suggestions(&self.session_id, crate::session_data::now_ms(), cx));
        drop(memo_span);
        let same = self.conv_memo.as_ref().is_some_and(|(at, tree)| {
            Rc::ptr_eq(at, &cards)
                && match (tree, &suggestions) {
                    (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                }
        });
        if same {
            // Last frame's trailing suggestions come off again below.
            self.conv_cards.truncate(self.conv_base);
        } else {
            // #EXP-2293: a waiting plan / question is the band's (THE
            // decision card), never the transcript's.
            let (asks, rest): (Vec<_>, Vec<_>) = cards.iter().cloned().partition(crate::decision_card::is_band_ask);
            self.own_asks = asks;
            self.conv_base = rest.len();
            self.conv_cards = rest;
            crate::surface_card::sync_rows(cx.entity_id(), &self.conv_cards, cx);
            self.tree_suggestions = suggestions.as_deref().cloned().unwrap_or_default();
            self.conv_memo = Some((cards, suggestions));
        }
        // The calls the window shows (a card whose call is above it sits at
        // the head).
        let shown: HashSet<FeedItemId> = self
            .rows
            .iter()
            .flat_map(|spec| spec.item_indices().iter().filter_map(|&ix| self.feed.items().get(ix)).map(|item| item.id))
            .collect();
        // #FEED-231: a call's preview names the card it posted or edited.
        let calls: Vec<(u64, &str, Option<&str>)> = self
            .feed
            .items()
            .iter()
            .filter(|item| shown.contains(&item.id))
            .filter_map(|item| match &item.kind {
                FeedKind::Tool { name, settled: true, failed: false, preview, .. } => {
                    let card = preview.as_ref().and_then(|preview| preview.id.as_deref());
                    domain::ask_dock::card_call_row(name).map(|row| (item.id, row, card))
                }
                _ => None,
            })
            .collect();
        // #FEED-327 HELD CARDS: while older transcript can still load (rows
        // above the window, or a page the device still holds), a decided
        // card whose call is not loaded is not drawn: the page bringing its
        // call draws it in place, never in a pile above the first row.
        let older = self.window_start() > 0 || (self.history_truncated && !self.history_exhausted);
        let (anchors, head, open) = crate::surface_card::anchor_cards(&calls, &self.conv_cards, older);
        self.conv_anchors = anchors;
        self.conv_unanchored = head;
        self.conv_open = open;
        // #EXP-1732: a ROOT's view = its chat's Chat tab: the tree's
        // suggested tasks too (dock.json: an open item docks; a settled
        // card stays inline, at the tail).
        let docked = crate::session_chat::docked_ids(&self.tree_suggestions);
        self.conv_trailing.clear();
        // #EXP-1943 (session-card.json THE LIVE CHAT): a RUNNING call with
        // no report in the feed yet = its card after the feed's last row.
        let now = crate::session_data::now_ms();
        let pending: Vec<domain::session_tree::SessionChatRow> = self
            .call_fold
            .pending()
            .map(|call| domain::session_tree::SessionChatRow::Session {
                id: format!("call-card-{}", call.id),
                card: domain::session_tree::call_card(call, None, now),
            })
            .collect();
        let calls = !pending.is_empty();
        for row in pending {
            self.conv_trailing.push(self.conv_cards.len());
            self.conv_cards.push(row);
        }
        for row in &self.tree_suggestions {
            if !docked.contains(row.id()) {
                self.conv_trailing.push(self.conv_cards.len());
                self.conv_cards.push(row.clone());
            }
        }
        if !same || calls || self.conv_prints.len() != self.conv_cards.len() {
            self.conv_prints = self.conv_cards.iter().map(|row| conversation_card_fingerprint(Some(row))).collect();
        }
    }

    /// #EXP-2741 (transcript-grouping.json ASK INPUTS): the window's relay
    /// rows that forward a child's plan / question, each as THE origin card
    /// ([`crate::chat_tab_transcript::relay_ask_card`]) over this session's
    /// synced messages (its chat's page for a root), the origin read by id
    /// from the messages collection. Derived when the rows or the messages
    /// moved, never per frame; the main tab only.
    pub(super) fn refresh_relay_asks(&mut self, main: bool, cx: &App) {
        use std::hash::{Hash as _, Hasher as _};
        let Some(store) = sync::Store::try_global(cx).filter(|_| main) else {
            self.relay_asks.clear();
            self.relay_asks_key = None;
            return;
        };
        let messages = crate::session_data::messages_of_session(&self.session_id, cx);
        let all = store.collections().messages.read(cx);
        let key = {
            let mut hasher = std::hash::DefaultHasher::new();
            (self.feed_epoch, self.feed.generation(), self.window_start(), Rc::as_ptr(&messages) as usize, all.revision()).hash(&mut hasher);
            hasher.finish()
        };
        if self.relay_asks_key == Some(key) {
            return;
        }
        self.relay_asks_key = Some(key);
        self.relay_asks.clear();
        let items = self.feed.items();
        for spec in &self.rows {
            let FeedRowSpec::Single { item, .. } = spec else { continue };
            let Some(item) = items.get(*item) else { continue };
            let FeedKind::UserMessage { text, subagent_id: None, .. } = &item.kind else { continue };
            if let Some(row) = crate::chat_tab_transcript::relay_ask_card(text, &messages, |id| all.get(id)) {
                let print = conversation_card_fingerprint(Some(&row));
                self.relay_asks.insert(item.id, (row, print));
            }
        }
    }

    /// #EXP-2741: relay `item`'s origin card: its relay name line (the
    /// press opens the child) over THE card. A WAITING one = THE decision
    /// card (the band's: pages, pictures, questions, Approve / Changes
    /// needed; its fold glyph folds it to the chat row); an answered one =
    /// the Conversation's chat row. Either answers the origin message
    /// (`sessions.answer`).
    pub(super) fn render_relay_ask(&self, item: FeedItemId, window: &Window, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let (row, _) = self.relay_asks.get(&item)?;
        let sender = self.item_layout(item).and_then(|layout| layout.sender.as_ref().map(|sender| (layout.name, sender)));
        let team_id = self.ref_team_id(cx);
        let text = crate::session_chat::ChatText::team(team_id.as_deref()).answering(self.may_message);
        crate::session_chat::relay_ask_row(
            crate::session_chat::RelayAsk {
                id: SharedString::from(format!("steer-relay-ask-{item}")),
                name: sender.map(|(_, sender)| sender.display_name()),
                link: sender.filter(|(name, _)| *name).and_then(|(_, sender)| sender.link.clone()),
                answer: self.may_message,
            },
            row,
            &text,
            &self.images,
            window,
            cx,
        )
    }

    /// The unanchored conversation cards painted above the first row (web's
    /// `head`): all of them while the projection has a row to sit on.
    pub(super) fn conv_head(&self) -> &[usize] {
        if self.rows.is_empty() {
            &[]
        } else {
            &self.conv_unanchored
        }
    }

    /// …and with no row at all they are synthetic rows of their own, after
    /// the orphan workflow cards and before the working row.
    /// #EXP-2087: then the WAITING cards with no call in the feed (an open
    /// card never sits above the transcript).
    /// #EXP-1732: then a root's settled suggested-tasks cards, always the
    /// last cards.
    pub(super) fn conv_tail(&self) -> Vec<usize> {
        let mut tail = if self.rows.is_empty() { self.conv_unanchored.clone() } else { Vec::new() };
        tail.extend(self.conv_open.iter().copied());
        tail.extend(self.conv_trailing.iter().copied());
        tail
    }

    /// #NEW-146 (elicitation-card.json LIVE, `feedCardCases`): the posted
    /// elicitation card a question frame draws as (its chat row and
    /// measure), `None` = the frame stays.
    pub(super) fn elicitation_row(&self, card: &steer::feed::QuestionCard) -> Option<&(domain::session_tree::SessionChatRow, u64)> {
        let cards = self.elicitation_cards.as_ref()?;
        if cards.messages.is_empty() {
            return None;
        }
        let id = domain::elicitation_card::elicitation_feed_card(&cards.messages, &card.question_id, card.resolved)?;
        cards.rows.get(&id)
    }

    /// #NEW-146: a frame drawn as THE posted elicitation card (its form or
    /// URL review, answered via `sessions.answer`, × = cancel), painted by
    /// the chat's own row painter like the conversation cards.
    pub(super) fn render_elicitation_frame(&self, card: &steer::feed::QuestionCard, window: &Window, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let (row, _) = self.elicitation_row(card)?;
        let row = row.clone();
        let team_id = self.ref_team_id(cx);
        let text = crate::session_chat::ChatText::team(team_id.as_deref()).answering(self.may_message);
        crate::session_chat::card_row(&row, &self.session_id, std::slice::from_ref(&row), &text, &self.images, window, cx)
    }

    /// The conversation cards at `indices`, painted by the chat screen's
    /// own row painter (the inline plan / question answers while the reader
    /// may message the session).
    pub(super) fn render_conversation_cards(&self, indices: &[usize], window: &Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let team_id = self.ref_team_id(cx);
        let text = crate::session_chat::ChatText::team(team_id.as_deref()).answering(self.may_message);
        let cards: Vec<AnyElement> = indices
            .iter()
            .filter_map(|&index| self.conv_cards.get(index).cloned())
            .filter_map(|row| crate::session_chat::card_row(&row, &self.session_id, &self.conv_cards, &text, &self.images, window, cx))
            .collect();
        v_flex().w_full().min_w_0().gap(px(transcript::GAP_BLOCK)).children(cards).into_any_element()
    }

    /// A `/new` / `/compact` divider's `HH:mm`: the feed's divider lines of
    /// that kind paired newest back with the session's synced ones.
    pub(super) fn divider_time(&self, item_id: FeedItemId, kind: domain::chats::DividerKind, cx: &App) -> String {
        let is_kind = |text: &str| domain::chats::command_divider(text) == Some(kind);
        let from_end = self
            .feed
            .items()
            .iter()
            .rev()
            .filter(|item| matches!(&item.kind, FeedKind::UserMessage { text, .. } if is_kind(text)))
            .position(|item| item.id == item_id);
        let Some(from_end) = from_end else { return String::new() };
        let messages = crate::session_data::messages_of_session(&self.session_id, cx);
        let mut synced: Vec<&domain::rows::MessageRow> = messages
            .iter()
            .filter(|message| {
                message.author_kind.as_deref() == Some(domain::contract::MESSAGE_AUTHOR_KIND_USER)
                    && message.card.is_none()
                    && is_kind(message.body_text())
            })
            .collect();
        synced.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        synced
            .iter()
            .rev()
            .nth(from_end)
            .map(|message| crate::session_chat::clock(message.created_at.as_deref()))
            .unwrap_or_default()
    }

    /// EXP-820: focus follows the composer's visibility EDGES, once per
    /// flip. A card becoming pending pulls the composer out from under the
    /// caret, so the view takes the keys (the root captures drive the card);
    /// the last card resolving brings the composer back, and a view still
    /// holding focus hands it to the field. Never steals from anything
    /// outside this view.
    pub(super) fn sync_card_focus(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let visible = self.composer_visible();
        if visible == self.composer_shown {
            return;
        }
        self.composer_shown = visible;
        // #EDE-65 lane O: the field is the chat document's Composer.
        let field = self.composer_doc.field_focus(cx).unwrap_or_else(|| self.input.read(cx).focus_handle(cx));
        if !visible {
            if self.inline.is_some() || self.pending_card_id().is_none() {
                return;
            }
            if field.is_focused(window) || window.focused(cx).is_none() {
                window.focus(&self.focus_handle, cx);
            }
        } else if self.focus_handle.is_focused(window) {
            window.focus(&field, cx);
        }
    }

    // ── Slash commands (EXP-724) ───────────────────────────────────────────

    /// Which catalog this session's composer offers. A row that names no
    /// agent is a claude run (contract order).
    pub(super) fn agent(&self) -> SessionAgent {
        // EXP-746: a local run KNOWS its agent.
        if let Some(session) = self.source.session() {
            return match session.agent() {
                coding::CodingAgent::Claude => SessionAgent::Claude,
                coding::CodingAgent::Codex => SessionAgent::Codex,
            };
        }
        // A REMOTE run has only its row to go on (#EXP-1792: no cli = claude).
        self.row
            .as_ref()
            .map_or(SessionAgent::Claude, slash_commands::agent_of)
    }

    /// EXP-746: the run's context/spend meter (the usage sheet's own block).
    pub(crate) fn usage(&self) -> Option<steer::SessionUsage> {
        self.feed.usage()
    }

    /// EXP-1051: the device's own accounting of what it SEEDED the context
    /// window with — latest-wins state beside [`Self::usage`], empty until the
    /// device publishes one (an older build never will, and then the sheet's
    /// bar is the conversation alone).
    pub(crate) fn context_layout(&self) -> Vec<steer::ContextSegment> {
        self.feed.context_layout().to_vec()
    }

    /// EXP-1261: whether the transcript left its top (the work body's top
    /// fade waits for it).
    pub(crate) fn body_scrolled(&self, cx: &App) -> bool {
        self.chat.scrolled(cx)
    }

    /// EXP-1294 — re-read THE Guide: the tree ROOT's `guide` (the chat's
    /// Guide), which is where this session's `sessions_show` pictures land.
    pub(super) fn refresh_guide(&mut self, cx: &mut gpui::Context<Self>) {
        let guide = crate::session_data::root_of(&self.session_id, cx).and_then(|root| root.guide);
        if guide != self.guide_results {
            self.guide_results = guide;
            // EXP-1172: a `sessions_show` tile appears (or goes) under its
            // call when the Guide changes — the list re-measures its rows so
            // an off-screen one does not keep a stale height.
            self.chat.remeasure_all(cx);
            cx.notify();
        }
    }

    // ── EXP-850 §3/§4/§5/§12: the derived rows ────────────────────────────

    /// The workflow card patched onto a tool row (§3: latest-wins per id, the
    /// `Workflow` call's own id), when this item IS that call.
    pub(super) fn workflow_of(&self, item: &FeedItem) -> Option<&steer::WorkflowState> {
        let FeedKind::Tool { call_id, .. } = &item.kind else {
            return None;
        };
        self.feed.workflow_for(call_id.as_deref()?)
    }

    /// The DUPLICATE warnings belonging to `workflow_id` (§4: they render
    /// under the card, and stay there when it collapses).
    pub(super) fn workflow_duplicates(&self, workflow_id: &str) -> Vec<crate::session_rows::DuplicateWarning> {
        // EXP-884: off the derived list, never a fresh walk per workflow row.
        self.duplicates
            .iter()
            .filter(|warning| warning.workflow_id.as_deref() == Some(workflow_id))
            .cloned()
            .collect()
    }

    /// What a row carries BEYOND its feed item — the workflow card's live
    /// state, the file card under it, the fold flags. Folded into the row's
    /// fingerprint ([`transcript_rows::fold_extra`]) so a card that grew
    /// re-measures the row it hangs under.
    pub(super) fn row_extra(&self, spec: &FeedRowSpec, cx: &App) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::hash::DefaultHasher::new();
        let items = self.feed.items();
        for &ix in spec.item_indices() {
            let Some(item) = items.get(ix) else {
                continue;
            };
            // EXP-1279/EXP-1241: the Script card's disclosure, and the
            // comment card's body once its row syncs.
            if let FeedKind::Tool { name, .. } = &item.kind {
                if steer::script_card::is_script_tool(name) {
                    self.expanded_cards.contains(&item.id).hash(&mut hasher);
                }
                if steer::exp_tool_row(name) == Some(COMMENTS_CREATE_ROW) {
                    self.comment_call_body_len(item, cx).hash(&mut hasher);
                }
            }
            // #NEW-146: the posted elicitation card a frame draws as.
            if let Some((_, print)) = item.question().and_then(|card| self.elicitation_row(card)) {
                print.hash(&mut hasher);
            }
            // #EXP-2741: a relay's origin card (its state, its fold, its step).
            if let Some((row, print)) = self.relay_asks.get(&item.id) {
                print.hash(&mut hasher);
                crate::decision_card::is_folded(row.id(), cx).hash(&mut hasher);
                crate::plan_card::current_step(row.id(), cx).hash(&mut hasher);
            }
            // Session 58cb32df: the conversation cards after this call.
            if let Some(cards) = self.conv_anchors.get(&item.id) {
                for &card in cards {
                    self.conv_prints.get(card).hash(&mut hasher);
                }
            }
            if let Some(workflow) = self.workflow_of(item) {
                // EXP-1240: the Work card's folded row opens in place.
                self.open_work_folds.contains(&workflow.id).hash(&mut hasher);
                workflow.agents.len().hash(&mut hasher);
                workflow.done_agents().hash(&mut hasher);
                workflow.phases.len().hash(&mut hasher);
                workflow.status.as_str().hash(&mut hasher);
                workflow.summary.as_ref().map(String::len).hash(&mut hasher);
                self.workflow_duplicates(&workflow.id).len().hash(&mut hasher);
                for agent in &workflow.agents {
                    agent.state.as_str().hash(&mut hasher);
                }
            }
        }
        // EXP-916: an edited-files card re-measures when its fold or any of
        // its rows opens (the card itself grows with the run, which the
        // member ids already fold in above).
        if let FeedRowSpec::Edits { id, .. } = spec {
            self.expanded_cards.contains(id).hash(&mut hasher);
            // WHICH paths are open, not how many: a reader who folds the live
            // row and opens another keeps the count and changes the height.
            match self.expanded_edit_rows.get(id) {
                None => u64::MAX.hash(&mut hasher),
                Some(open) => {
                    open.len().hash(&mut hasher);
                    // Order-free, because a `HashSet` has no order to hash.
                    open.iter()
                        .map(|path| {
                            let mut one = std::hash::DefaultHasher::new();
                            path.hash(&mut one);
                            one.finish()
                        })
                        .fold(0u64, |acc, one| acc ^ one)
                        .hash(&mut hasher);
                }
            }
        }
        hasher.finish()
    }

    /// EXP-1241: how long the comment a settled comment call posted is, as
    /// this client sees it (the synced row's body, `None` before it syncs).
    pub(super) fn comment_call_body_len(&self, item: &FeedItem, cx: &App) -> Option<usize> {
        let FeedKind::Tool { preview: Some(preview), .. } = &item.kind else {
            return None;
        };
        let comment_ref = preview.refs.iter().find(|r| r.kind == "comment")?;
        let store = sync::Store::try_global(cx)?;
        let comment = store.collections().comments.read(cx).get(&comment_ref.id).cloned()?;
        Some(comment.body.as_deref().map_or(0, str::len))
    }

    /// §5 — the caption of the newest RUNNING workflow, which replaces the
    /// working verb (and, on the session list rows, the row's second line).
    pub(crate) fn running_workflow_caption(&self) -> Option<String> {
        self.feed.running_workflow().map(steer::workflow_caption)
    }

    /// §5 — what the synthetic working row says right now.
    pub(super) fn working_caption(&self) -> String {
        let workflow = self.running_workflow_caption();
        crate::session_rows::working_caption(&crate::session_rows::WorkingFacts {
            started_at: self.feed.turn_started_at(),
            tokens: self.feed.turn_tokens(),
            now_ms: chrono::Utc::now().timestamp_millis(),
            workflow: workflow.as_deref(),
            writing: self.feed.turn_writing(),
        })
    }

    /// §5 — the working row's own beat. The duration ticks in SECONDS and the
    /// feed is clock-free, so the row needs a wakeup of its own; it repaints
    /// only while the run is actually working, so an idle session pays a
    /// timer and nothing else.
    pub(super) fn arm_working_tick(&self, cx: &mut gpui::Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(WORKING_TICK).await;
            if this
                .update(cx, |this, cx| {
                    // EXP-1324: a background task's elapsed time ticks in the
                    // Queue even between turns.
                    // #EXP-1943: a running call's card counts seconds too.
                    if this.working_now() || !this.feed.background_tasks().is_empty() || this.call_fold.running()
                        || this.row.as_ref().is_some_and(domain::session_tree::call_running)
                    {
                        cx.notify();
                    }
                })
                .is_err()
            {
                return;
            }
        })
        .detach();
    }

    /// EXP-856 §4 — raise the OS notification for a `duplicate` edge, ONCE
    /// per agent id however often the edge repeats (a republished frame, a
    /// reopened tab's replay). The amber row in the transcript is the
    /// in-app half and renders regardless.
    pub(super) fn note_duplicate_agent(&mut self, event: &steer::ActivityEvent, cx: &mut App) {
        let steer::ActivityEvent::Subagent {
            id,
            status: SubagentStatus::Duplicate,
            detail,
            ..
        } = event
        else {
            return;
        };
        let Some(detail) = detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) else {
            return;
        };
        if !self.duplicates_notified.insert(id.clone()) {
            return;
        }
        crate::os_notifications::raise_duplicate_agent(&self.session_id, detail, cx);
    }

    /// Whether this view drives an in-process engine (the header's kill copy
    /// and the screen's banners fork on it).
    pub(crate) fn is_local(&self) -> bool {
        self.source.steerable_session().is_some()
    }



    /// Re-derive the `/` menu from the draft. Pure in, pure out — the only
    /// state it carries is the Escape dismissal, which lasts exactly as long
    /// as the draft it was pressed on.
    pub(super) fn refresh_slash(&mut self, cx: &mut gpui::Context<Self>) {
        let draft = self.input.read(cx).value().to_string();
        if self.slash_dismissed_for.as_deref() == Some(draft.as_str()) {
            self.slash = None;
            return;
        }
        self.slash_dismissed_for = None;
        // NEW-2: the contract catalog, then the team's prompts; the agent's
        // own commands stay hidden.
        // #EXP-2079 (`assistant.chatTeams` (4)): the chat teams' prompts.
        let prompts: Vec<slash_commands::SlashPrompt> = self
            .ref_team_id(cx)
            .filter(|_| sync::Store::try_global(cx).is_some())
            .map(|team_id| {
                crate::queries::team_prompts(cx, &team_id)
                    .0
                    .iter()
                    .map(slash_commands::SlashPrompt::from)
                    .collect()
            })
            .unwrap_or_default();
        let items = slash_commands::slash_items(&draft, Some(self.agent()), &prompts);
        self.slash = if items.is_empty() {
            None
        } else {
            let selected = self
                .slash
                .as_ref()
                .map_or(0, |menu| menu.selected)
                .min(items.len() - 1);
            Some(SlashMenu { items, selected })
        };
    }

    /// NEW-2 (web `session-composer` `pickPrompt`): a picked prompt's BODY
    /// (`prompts.get`, the only body path: the shape is body-less) REPLACES
    /// the `/name` draft the menu was open on, to be edited and sent. A draft
    /// that moved on meanwhile is left alone; a failed fetch is the
    /// `Couldn't load <name>` toast. The menu stays shut for the draft it
    /// was picked on either way.
    pub(super) fn pick_prompt(
        &mut self,
        prompt: slash_commands::SlashPrompt,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.slash_dismissed_for = Some(self.input.read(cx).value().to_string());
        cx.notify();
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            crate::action_error::failed_action("load", &prompt.name, None, cx);
            return;
        };
        let id = prompt.id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api::prompts::get(&trpc, &id) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(full) => {
                    if slash_commands::slash_query(&this.input.read(cx).value()).is_none() {
                        return;
                    }
                    this.slash = None;
                    chat_tab_composer::mirror_draft(&this.input, full.body, window, cx);
                    cx.notify();
                }
                Err(err) => crate::action_error::failed_action_err("load", &prompt.name, &err, cx),
            });
        })
        .detach();
    }

    // -- keyboard capture (runs BEFORE the textarea's own handlers) ---------

    /// EXP-724: a context-discarding command asks first. The publisher runs
    /// whatever it receives, so the confirm is entirely the client's — same
    /// words on all four viewers.
    pub(super) fn prompt_command(&mut self, name: &str, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let view = cx.entity().downgrade();
        let opener = window.window_handle();
        let spec = AlertSpec::new(
            slash_commands::confirm_title(name),
            slash_commands::CONFIRM_BODY,
            slash_commands::confirm_button(name),
        )
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, cx| {
            let view = view.clone();
            // The alert's own window is not the one holding the composer.
            let _ = opener.update(cx, move |_, window, cx| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |this, cx| this.send_confirmed(window, cx));
                }
            });
            true
        });
        native_dialog::open_alert(window, cx, spec);
    }

    pub(super) fn send(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if !self.can_send(cx) {
            return;
        }
        let text = self.input.read(cx).value().to_string();
        // EXP-820: the draft is always a MESSAGE — a card's free text is
        // typed in the card itself, and the composer is hidden while one is
        // pending.
        if let Some(parsed) = parse_command(&text, self.agent()) {
            // A slash command is the WHOLE message (web's rule): staged
            // attachments would ride a command as a message, so the send
            // refuses with the ×4 copy.
            if !self.pending_images.is_empty() {
                crate::toast::show(
                    crate::toast::Toast::error(slash_commands::ATTACHMENTS_BLOCK_COMMAND),
                    window,
                    cx,
                );
                return;
            }
            if parsed.command.confirm {
                self.prompt_command(parsed.command.name, window, cx);
                return;
            }
        }
        self.send_confirmed(window, cx);
    }

    /// EXP-790: the Stop half of the composer's one button — interrupt the
    /// running turn without ending the session. EXP-1294: `sessions.stop`,
    /// the same call as the header's Stop (the server interrupts the host
    /// through the relay), so it reaches a session hosted anywhere.
    ///
    /// EXP-873: a Stop drops every message the agent has not read yet (the
    /// queue bar, held and sent alike — the CLI's `cancel_queued`), so their
    /// text goes back into the composer, in order, rather than vanishing:
    /// the draft is empty whenever the button shows Stop, and the person
    /// can edit and re-send. The device's empty `queue` frame confirms.
    pub(super) fn stop_turn(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        // Web parity (chat-screen `busy` = the ROOT's): the composer's
        // Stop interrupts the root's turn only; a busy child never shows it.
        stop_session(&self.session_id, cx);
        let unread = self.feed.take_queue();
        if !unread.is_empty() {
            let held = unread
                .iter()
                .map(|message| message.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let draft = restore_unread_to_draft(&self.input.read(cx).value(), &held);
            self.input
                .update(cx, |state, cx| state.set_value(draft, window, cx));
        }
        cx.notify();
    }

    /// EXP-790: Stop shows while the agent is WORKING — a live turn with
    /// nothing waiting on the reader — and only to a reader who may stop it;
    /// Send otherwise, and always once there is a draft to send.
    pub(super) fn shows_stop(&self, cx: &App) -> bool {
        let has_draft =
            !self.input.read(cx).value().trim().is_empty() || !self.pending_images.is_empty();
        // Web parity (chat-screen: "the ROOT's busy: Stop stops the root,
        // so a busy child never shows it").
        let working = if self.tree_scope {
            self.working_now()
        } else {
            self.working
        };
        working && !has_draft && self.may_message
    }

    pub(super) fn send_confirmed(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if !self.can_send(cx) {
            return;
        }
        let text = self.input.read(cx).value().to_string();
        self.notice = None;
        // NEW-2: `/effort <level>` changes the launch option exactly like
        // the "+" menu's Effort pick (`sessions.configure`), never a message.
        if let Some(level) = slash_commands::effort_level(&text, self.agent()) {
            self.input.update(cx, |state, cx| state.set_value("", window, cx));
            self.configure_now(
                api::sessions::ConfigureInput {
                    session_id: self.session_id.to_string(),
                    effort: Some(Some(level)),
                    ..Default::default()
                },
                cx,
            );
            return;
        }
        // EXP-1537: the field stays editable while the send is in flight;
        // what lands takes out only what was sent (`composer_send`).
        let sent = self.pending_images.content(text.clone());
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            crate::action_error::failed_action("send", "the message", None, cx);
            return;
        };
        // #EXP-1715: every turn to the viewer's Assistant carries its Teams
        // pick (null = every team); #EXP-2122: a plain root's once changed.
        let scope = self.teams_scope(cx);
        // #FEED-204: an ended editor root's send to another device.
        let editor_move = self.editor_device.as_ref().and_then(crate::device_move::EditorDevice::move_target);
        // #EXP-1729: an ended editor root's held Account / Model picks ride
        // the send (`{sessionId, text, account, model}`; reviveRoot applies
        // them), or the move's `{appId, deviceId, …}`.
        let editor_picks = self.editor_runner.as_ref().map(|runner| runner.picks.clone());
        let editor_move = (editor_move, editor_picks);
        // #EXP-1793: an agent chat's changed MCP servers pick rides the send.
        let mcp_ids = self.mcp_send_ids();
        // #FEED-316: and its turn's Computer use pick.
        let computer_use = self.computer_use_send(cx);
        // #FEED-237 (message-delivery.json): a message INTO this session
        // clears the field, its files and its synced draft at the press and
        // becomes an outbox bubble at the transcript's bottom; the uploads
        // (FILES: persisted with the entry) and the send outlive the view
        // and a failure is the bubble's red mark. A move of an ended editor
        // root (no session to land in) keeps the old path.
        if editor_move.0.is_none() {
            let mut input = Self::message_input(&editor_move, &self.session_id, &text, Vec::new());
            input.scope_team_ids = scope;
            input.mcp_server_ids = mcp_ids;
            input.computer_use = computer_use;
            if !self.pending_images.is_empty() && crate::queries::attachment_transport(cx).is_none() {
                crate::action_error::failed_action("upload", "the attachment", None, cx);
                return;
            }
            if let Some(ids) = input.mcp_server_ids.clone() {
                self.mcp_sent(ids);
            }
            // #EXP-2249: a chat sent leads the chat recents.
            if let Some(team) = self.plain_team(cx) {
                crate::scope_pill::record(crate::scope_pill::Surface::Chat, &team, None, cx);
            }
            let jobs = self.pending_images.jobs();
            self.pending_images.retain_keys(&[]);
            self.clear_at_press(window, cx);
            // #EXP-2520 FOLLOW (`followCases`): the reader's own send
            // follows from anywhere.
            self.chat.scroll_to_end();
            crate::session_outbox::send(&self.session_id.to_string(), &text, input, jobs, cx);
            cx.notify();
            return;
        }
        if self.pending_images.is_empty() {
            let mut input = Self::message_input(&editor_move, &self.session_id, &text, Vec::new());
            input.scope_team_ids = scope;
            input.mcp_server_ids = mcp_ids;
            input.computer_use = computer_use;
            self.post_message(input, sent, window, cx);
            return;
        }
        // EXP-702: steer images upload to the SESSION route, not the issue's
        // — a screenshot pasted into a steering conversation is not part of
        // the issue's Files.
        let session_id = self.session_id.clone();
        let Some(transport) = crate::queries::attachment_transport(cx) else {
            crate::action_error::failed_action("upload", "the attachment", None, cx);
            return;
        };
        // Sequential + idempotent per image: a mid-batch failure keeps the
        // composer intact and a retry only uploads the rest (web parity).
        let jobs = self.pending_images.jobs();
        let file_keys = composer_images::file_keys(&jobs);
        // The sealing facts are the text's (the embeds name no one): read
        // now, so the send needs nothing of the view once the uploads land.
        let mut probe = api::sessions::SendInput::message(&session_id, &text, Vec::new());
        probe.text = Some(text.clone());
        let plan = crate::sealing::plan_send(&probe, cx);
        let mcp_settle = mcp_ids.clone();
        self.sending = true;
        cx.notify();
        // EXP-1537: the uploads AND the send run in one background job that
        // holds nothing of the view, so closing it never cancels either.
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let resolved = composer_images::upload_all(jobs, |filename, content_type, bytes| {
                        transport.upload_session(&session_id, filename, content_type, bytes)
                    })
                    .map_err(|(resolved, error)| composer_images::UploadSendError::Upload(resolved, error))?;
                    let message = composer_images::uploaded_message(&text, &file_keys, &resolved);
                    let ids = resolved.iter().map(|(_, id, _)| id.clone()).collect();
                    let mut input = Self::message_input(&editor_move, &session_id, &message, ids);
                    input.scope_team_ids = scope;
                    input.mcp_server_ids = mcp_ids.clone();
                    input.computer_use = computer_use;
                    match crate::sealing::send_blocking(&trpc, &input, &plan) {
                        Ok(_) => Ok(()),
                        Err(err) => Err(composer_images::UploadSendError::Send(resolved, err)),
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = false;
                match outcome {
                    Ok(()) => {
                        if let Some(ids) = mcp_settle {
                            this.mcp_sent(ids);
                        }
                        this.settle_sent(&sent, window, cx)
                    }
                    Err(composer_images::UploadSendError::Upload(resolved, error)) => {
                        // Keep what landed so a retry uploads only the rest.
                        this.pending_images.note_uploaded(&resolved);
                        log::warn!("[ui] steer composer upload failed: {error}");
                        // FEED-79: the error toast; Retry sends again (only
                        // the rest uploads).
                        let viewer = cx.entity().downgrade();
                        crate::action_error::failed_action_with_retry(
                            "upload",
                            "the attachment",
                            None,
                            move |window, cx| {
                                let _ = viewer.update(cx, |this, cx| this.send(window, cx));
                            },
                            cx,
                        );
                    }
                    Err(composer_images::UploadSendError::Send(resolved, err)) => {
                        this.pending_images.note_uploaded(&resolved);
                        crate::action_error::failed_action_err("send", "the message", &err, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// #FEED-204: a message into the session, or (`editor_move`'s move:
    /// team, app, device) the `sessions.send({appId, deviceId})` that revives
    /// an ended editor root on another device; #EXP-1729: either naming the
    /// held picks.
    pub(super) fn message_input(
        (editor_move, picks): &EditorRevive,
        session_id: &str,
        text: &str,
        attachment_ids: Vec<String>,
    ) -> api::sessions::SendInput {
        let mut input = match editor_move {
            Some((team_id, app_id, device_id)) => {
                crate::chat_launch::app_send_input(team_id, app_id, Some(device_id.as_str()), text, attachment_ids)
            }
            None => api::sessions::SendInput::message(session_id, text, attachment_ids),
        };
        if let Some(picks) = picks {
            picks.apply(&mut input, false);
        }
        input
    }

    /// #EXP-1729: an ended app editor root's held Account / Model picks
    /// (`None` anywhere else).
    pub(crate) fn set_editor_runner(
        &mut self,
        runner: Option<crate::launch_options::EditorRunner>,
        cx: &mut gpui::Context<Self>,
    ) {
        let same = match (&self.editor_runner, &runner) {
            (Some(current), Some(next)) => current.same_as(next),
            (None, None) => true,
            _ => false,
        };
        self.editor_runner = runner;
        if !same {
            cx.notify();
        }
    }

    /// #FEED-204: the app editor's Device row (`None` anywhere else).
    pub(crate) fn set_editor_device(
        &mut self,
        device: Option<crate::device_move::EditorDevice>,
        cx: &mut gpui::Context<Self>,
    ) {
        let same = match (&self.editor_device, &device) {
            (Some(current), Some(next)) => current.same_as(next),
            (None, None) => true,
            _ => false,
        };
        self.editor_device = device;
        if !same {
            cx.notify();
        }
    }

    /// EXP-1294 — the database is the bus: a message is a `messages` row
    /// (`sessions.send{sessionId}`) the hosting device picks up; one to an
    /// idle session resumes it, one to an ended session continues it.
    /// EXP-1537: once the row is in, the draft settles against `sent` (the
    /// field as Send found it); a refusal keeps the field and toasts.
    pub(super) fn post_message(
        &mut self,
        input: api::sessions::SendInput,
        sent: ComposerContent,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            crate::action_error::failed_action("send", "the message", None, cx);
            return;
        };
        let plan = crate::sealing::plan_send(&input, cx);
        // #EXP-1793: a carried MCP servers pick is the conversation's once in.
        let mcp_settle = input.mcp_server_ids.clone();
        self.sending = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::sealing::send_blocking(&trpc, &input, &plan) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = false;
                match result {
                    Ok(_) => {
                        if let Some(ids) = mcp_settle {
                            this.mcp_sent(ids);
                        }
                        this.settle_sent(&sent, window, cx)
                    }
                    Err(err) => crate::action_error::failed_action_err("send", "the message", &err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Push a composed message at the agent. `false` = it did not go out and
    /// the caller keeps its draft.
    ///
    /// EXP-746: a LOCAL session has no publisher in front of its composer, so
    /// a `/` command has to be recognised here and handed to the engine as a
    /// command — a remote one is recognised by the publisher instead, which is
    /// why the wire keeps carrying commands as ordinary `input` text.
    pub(super) fn deliver(&self, message: &str) -> bool {
        let Some(session) = self.source.steerable_session() else {
            return self
                .source
                .handle()
                .is_some_and(|handle| handle.send_message(message));
        };
        match parse_command(message, self.agent()) {
            Some(parsed) => session.run_command(parsed.command.name, &parsed.args),
            None => session.send_prompt(message.to_string()),
        }
        true
    }

    /// EXP-877 — send `text` to the agent as a message, WITHOUT going near
    /// the composer. The model picker's whole implementation: `/model
    /// <alias>` is a prompt the CLI acts on, so it rides `sessions.send` —
    /// the same path Enter ends up on — queues mid-turn like anything else
    /// and the republished `config_state` is the confirmation.
    ///
    /// Deliberately NOT "type it into the field and press Enter": that
    /// clobbered a half-written draft, and a pick made while one was in the
    /// field either did nothing or left `/model opus` sitting there when the
    /// send bailed. A refusal is a toast, never silence.
    pub(super) fn send_command(&mut self, text: &str, cx: &mut gpui::Context<Self>) {
        if !self.run_open() {
            self.notice = Some(SharedString::from(NOT_CONNECTED));
            cx.notify();
            return;
        }
        // The database is the bus (EXP-1294): the command is a `messages`
        // row like any other, so it reaches a session hosted anywhere —
        // the session view and a root's composer alike.
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            crate::action_error::failed_action("change", "the model", None, cx);
            return;
        };
        let input = api::sessions::SendInput::message(&self.session_id, text, Vec::new());
        let plan = crate::sealing::plan_send(&input, cx);
        self.notice = None;
        cx.notify();
        cx.spawn(async move |_this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::sealing::send_blocking(&trpc, &input, &plan) })
                .await;
            if let Err(err) = result {
                let _ = cx.update(|cx| crate::action_error::failed_action_err("change", "the model", &err, cx));
            }
        })
        .detach();
    }

    /// #FEED-237: the session composer at the press: the field and its
    /// synced draft (composer-draft.json) empty at once.
    pub(super) fn clear_at_press(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.input.update(cx, |state, cx| state.set_value("", window, cx));
        self.draft_seen = String::new();
        self.composer_draft.write_now("", cx);
        self.notice = None;
        self.slash = None;
        self.slash_dismissed_for = None;
    }

    /// EXP-1537: a landed send takes out of the draft only what it sent
    /// (`composer_send::after_send`): text typed and files added meanwhile
    /// stay.
    pub(super) fn settle_sent(&mut self, sent: &ComposerContent, window: &mut Window, cx: &mut gpui::Context<Self>) {
        composer_images::settle_sent(&self.input, &mut self.pending_images, sent, window, cx);
        // #FEED-219: the field the send leaves is written at once.
        self.draft_seen = self.input.read(cx).value().to_string();
        self.composer_draft.write_now(&self.draft_seen.clone(), cx);
        self.notice = None;
        if self.input.read(cx).value().is_empty() {
            self.slash = None;
            self.slash_dismissed_for = None;
        }
    }

    /// Add clipboard / picked / dropped files to the draft — the shared
    /// composer strip's rules (#EXP-1841 `domain::composer_attachments`,
    /// the launch composer's exactly): an `[Image #k]` marker per image at
    /// the DRAWN field's caret (the document's Composer; the hidden draft
    /// state's caret is never moved), four images and four files.
    pub(crate) fn stage_images(
        &mut self,
        images: Vec<composer_images::StagedFile>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some((text, caret)) = self.composer_doc.field_draft(cx) else {
            self.notice = self.pending_images.stage(images, &self.input, window, cx);
            cx.notify();
            return;
        };
        let outcome = self.pending_images.stage_text(images, &text, caret);
        self.notice = outcome.notice;
        if let Some((at, inserted)) = outcome.inserted {
            if self.composer_doc.insert_at(at, &inserted, outcome.text.clone(), window, cx) {
                chat_tab_composer::mirror_draft(&self.input, outcome.text, window, cx);
            }
        }
        cx.notify();
    }

    /// Drop a staged entry and renumber the draft's markers behind it, in
    /// the drawn field even while it has the focus (#EXP-1841).
    pub(super) fn remove_pending(&mut self, key: u64, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some((text, caret)) = self.composer_doc.field_draft(cx) else {
            self.pending_images.remove(key, &self.input, window, cx);
            cx.notify();
            return;
        };
        if let Some((next, caret)) = self.pending_images.drop_text(key, &text, caret) {
            self.composer_doc.assign_draft(next.clone(), Some(caret), cx);
            chat_tab_composer::mirror_draft(&self.input, next, window, cx);
        }
        cx.notify();
    }

    /// Attach files (and the "+" menu's "Add file or image"): the native
    /// prompt with NO type filter, like web's any-file input.
    pub(super) fn pick_files(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        composer_images::pick_attachment_files(window, cx, |this, read, window, cx| this.stage_images(read, window, cx));
    }
}
