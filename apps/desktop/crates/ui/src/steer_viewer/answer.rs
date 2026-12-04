//! Answering: the answer lock, deep links, the answer panel's keyboard, the inline free-text field.

use super::*;

impl SteerSessionView {
    // ── Answering ──────────────────────────────────────────────────────────

    /// Whether this card's answer is in flight (a non-question row never is —
    /// it has no answer key).
    pub(super) fn is_answer_locked(&self, item: &FeedItem) -> bool {
        answer_key(item).is_some_and(|key| self.feed.is_answer_locked(&key))
    }

    /// Send one answer and lock the card. Always semantic: EXP-730 retired
    /// the raw-keystroke path, so every card is answered by its wire id.
    pub(super) fn answer(
        &mut self,
        item_id: FeedItemId,
        keys: Vec<String>,
        labels: Vec<String>,
        text: Option<String>,
        feedback: Option<String>,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(item) = self.feed.items().iter().find(|item| item.id == item_id) else {
            return;
        };
        // Not a question card: nothing to send, nothing to lock.
        let Some(key) = answer_key(item) else {
            return;
        };
        let Some(card) = item.question().cloned() else {
            return;
        };
        // The lock guards against a double send. A resolved step being
        // re-answered (EXP-820) still carries its first answer's `Acked`
        // state — that lock is history, not a guard — but a re-answer of its
        // own that is still `Sending` is.
        let sending = self
            .feed
            .answer_state(&key)
            .is_some_and(|state| state.status == AnswerStatus::Sending);
        if self.feed.is_answer_locked(&key) && (!card.resolved || sending) {
            return;
        }
        // EXP-1294: the database is the bus — a card the host filed as a
        // `messages` row is answered IN that row (`sessions.answer`); the
        // live layer (local engine / relay) answers only a card no row
        // carries yet.
        if let Some(message_id) = self.card_message_id(&card, cx) {
            let input = card_answer_input(&card, message_id, &keys, &labels, text.as_deref(), feedback);
            self.answer_via_server(&key, keys, labels, input, item_id, cx);
            return;
        }
        let question_id = card.question_id.as_str();
        // EXP-746: the OPTION KEYS are the same either way — an ACP option id
        // travels the wire verbatim (D3 retired the keystroke path), so the
        // only difference is who receives them.
        let sent = match &self.source {
            FeedSource::Local { session } => {
                session.answer(steer::RemoteAnswer {
                    question_id: question_id.to_string(),
                    ask_id: card.ask_id.clone(),
                    keys: keys.clone(),
                    text: text.clone(),
                });
                true
            }
            // A replay (and a journal read) is history: its questions were
            // answered — or dropped — when the run happened.
            FeedSource::Replay { .. } | FeedSource::Journal { .. } => false,
            FeedSource::Remote { handle } => handle
                .as_ref()
                .is_some_and(|handle| handle.send_answer(question_id, card.ask_id.as_deref(), &keys, text.as_deref())),
        };
        if !sent {
            self.notice = Some(SharedString::from(NOT_CONNECTED));
            cx.notify();
            return;
        }
        // A plan's "keep planning" note follows the reject as a message.
        if let Some(feedback) = feedback {
            if !self.deliver(&feedback) {
                self.notice = Some(SharedString::from(NOT_CONNECTED));
            }
        }
        self.feed.note_answer_sent(&key, keys, labels);
        // FEED-26: answering is the freshest activity there is — the quiet
        // that led up to the card was the reader's, not the agent's.
        self.last_activity = std::time::Instant::now();
        self.picked.remove(&key);
        // EXP-788: the highlight belongs to the card that was just answered;
        // the next card (an `<ask>` stepper's next step) starts clean.
        self.answer_cursor = None;
        self.answer_cursor_for = None;
        // EXP-820: an answer closes the card's inline field and, for a
        // re-opened step, folds it back into its answered row.
        if self.inline.as_ref().is_some_and(|inline| inline.item == item_id) {
            self.inline = None;
        }
        if self.editing_step == Some(item_id) {
            self.editing_step = None;
        }
        // The ack deadline is the CALLER's (the feed reads no clock).
        let deadline_key = key.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ANSWER_ACK_TIMEOUT).await;
            let _ = this.update(cx, |this, cx| {
                this.feed.fail_answer(&deadline_key);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// EXP-1294 — the `messages` row behind a pending card: this session's
    /// unanswered card row carrying the card's wire id ([`card_row_id`]).
    /// `None` = no row carries it (yet), and the live layer answers.
    pub(super) fn card_message_id(&self, card: &steer::feed::QuestionCard, cx: &App) -> Option<String> {
        let messages = crate::session_data::messages_of_session(&self.session_id, cx);
        card_row_id(&messages, &card.question_id)
    }

    /// #EXP-1561 (waiting-cards.json DISMISS): dismiss an engine ask's row
    /// (`sessions.answer({messageId, dismissed: true})`); the card locks
    /// like an answer, the device then declines the ask.
    pub(super) fn dismiss(&mut self, item_id: FeedItemId, cx: &mut gpui::Context<Self>) {
        let Some(item) = self.feed.items().iter().find(|item| item.id == item_id) else { return };
        let (Some(key), Some(card)) = (answer_key(item), item.question().cloned()) else { return };
        if self.feed.is_answer_locked(&key) {
            return;
        }
        let Some(message_id) = self.card_message_id(&card, cx) else { return };
        let input = api::sessions::AnswerInput { message_id, dismissed: Some(true), ..Default::default() };
        self.answer_via_server(&key, Vec::new(), Vec::new(), input, item_id, cx);
    }

    /// The list row holding the card `message_id` (a tool-posted
    /// Conversation card, or an engine ask's feed card by its row), when it
    /// is in the window yet.
    pub(super) fn card_row(&self, message_id: &str, cx: &gpui::Context<Self>) -> Option<usize> {
        let items = self.feed.items();
        let row_holding = |hit: &dyn Fn(&FeedItem) -> bool| {
            self.rows
                .iter()
                .position(|spec| spec.item_indices().iter().filter_map(|&index| items.get(index)).any(|item| hit(item)))
        };
        match self.conv_cards.iter().position(|row| row.id() == message_id) {
            Some(card) if self.conv_head().contains(&card) => Some(0),
            Some(card) => match self.conv_tail().iter().position(|&tail| tail == card) {
                Some(at) => Some(self.rows.len() + self.synced_tail.len() + self.orphan_workflows.len() + at),
                None => row_holding(&|item| self.conv_anchors.get(&item.id).is_some_and(|cards| cards.contains(&card))),
            },
            None => {
                let messages = crate::session_data::messages_of_session(&self.session_id, cx);
                row_holding(&|item| {
                    item.question()
                        .is_some_and(|card| card_row_id(&messages, &card.question_id).as_deref() == Some(message_id))
                })
            }
        }
    }

    /// waiting-cards.json DEEP LINKS (`?card=`, Needs you, a waiting chip,
    /// a notification): jump to the card `message_id` once it is loaded and
    /// laid out, then ring it ([`Self::deep_link_tick`] steps every frame).
    pub(crate) fn open_deep_link(&mut self, message_id: &str, cx: &mut gpui::Context<Self>) {
        // #EXP-2293 (waiting-cards.json): a waiting card is the band's: THAT
        // card becomes its front, unfolded; nothing to scroll to.
        if self.band_asks().iter().any(|(row, _)| row.id() == message_id) {
            crate::decision_card::bring_front(message_id, cx);
            cx.notify();
            return;
        }
        self.deep_link = Some((message_id.to_string(), Instant::now()));
        self.deep_link_mark = None;
        self.chat.pin(true);
        cx.notify();
    }

    /// The transcript (tests).
    #[cfg(test)]
    pub(crate) fn chat_for_test(&self) -> &crate::chat_tab_transcript::ChatTranscript {
        &self.chat
    }

    /// The pending deep link's target (tests).
    #[cfg(test)]
    pub(crate) fn deep_link_target(&self) -> Option<&str> {
        self.deep_link.as_ref().map(|(id, _)| id.as_str())
    }

    /// waiting-cards.json DEEP LINKS: one step of the pending deep link to
    /// the card `message_id`, taken `elapsed` ago; `true` = it settled (rung,
    /// missing, or dropped by the reader's own scroll). The list holds its
    /// place while it is pending: older rows page in ONE page a step until
    /// the card's row is loaded, the row is scrolled to the centre until a
    /// layout leaves it there, then it is ringed.
    pub(crate) fn deep_link_tick(&mut self, message_id: &str, elapsed: Duration, cx: &mut gpui::Context<Self>) -> bool {
        use domain::waiting_cards::{deep_link_step, DeepLinkInput, DeepLinkStep};
        if self.chat.take_reader_scrolled() {
            self.end_deep_link();
            return true;
        }
        self.chat.pin(true);
        let row = self.card_row(message_id, cx);
        let page = crate::chat_window::chat_messages(&self.session_id, cx);
        // #FEED-298: a page that landed restarts the clock (`deepLinkMs`
        // bounds a link that stopped making progress, never a long page-in).
        let mark = (self.rows.len(), self.window_start(), page.version);
        let mut elapsed = elapsed;
        if self.deep_link_mark.is_some_and(|asked| asked != mark) {
            self.deep_link_mark = None;
            elapsed = Duration::ZERO;
            if let Some((_, at)) = self.deep_link.as_mut() {
                *at = Instant::now();
            }
        }
        let paging = self.extend_window
            || self.history_request.is_some()
            || self.deep_link_page.as_ref().is_some_and(|(id, version)| id == message_id && *version == page.version);
        let input = DeepLinkInput {
            found: row.is_some(),
            laid_out: row.is_some() && self.chat.laid_out(cx),
            centred: row.is_some() && self.chat.reveal_settled(),
            paging,
            more: self.can_grow_window() || page.more,
            elapsed_ms: elapsed.as_millis() as u64,
        };
        match deep_link_step(input) {
            DeepLinkStep::Ring => {
                self.end_deep_link();
                crate::waiting_cards::highlight(message_id, cx);
                return true;
            }
            DeepLinkStep::Missing => {
                // Not in this chat's transcript: the ring still finds it
                // where else it shows (THE Dock's waiting card).
                self.end_deep_link();
                crate::waiting_cards::highlight(message_id, cx);
                return true;
            }
            DeepLinkStep::Scroll => {
                if let Some(ix) = row {
                    // #EDE-65 lane O: the document centres the row.
                    self.chat.reveal(ix, "center");
                }
            }
            DeepLinkStep::Page => {
                self.deep_link_mark = Some(mark);
                if self.can_grow_window() {
                    self.extend_window = true;
                } else if crate::chat_window::load_earlier(&self.session_id, cx) {
                    self.deep_link_page = Some((message_id.to_string(), page.version));
                }
            }
            DeepLinkStep::Wait if row.is_none() => {
                // A page in flight: its arrival renders again; a stalled one
                // still reaches `deepLinkMs` on this poll.
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(DEEP_LINK_POLL).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
                return false;
            }
            DeepLinkStep::Wait => {}
        }
        // The next step runs on the next frame (the layout it asked for).
        cx.notify();
        false
    }

    /// DEEP LINKS under a no-feed placeholder (waiting-cards.json NO FEED):
    /// no transcript to page or scroll. A waiting card drawn under it rings;
    /// anything else waits for the feed until `deepLinkMs`, then settles.
    pub(super) fn placeholder_deep_link(&mut self, waiting: &[usize], cx: &mut gpui::Context<Self>) {
        let Some((id, at)) = self.deep_link.clone() else { return };
        let shown = waiting.iter().any(|&index| self.conv_cards.get(index).is_some_and(|row| row.id() == id));
        if shown || at.elapsed().as_millis() as u64 >= domain::waiting_cards::WAITING_CARDS.constants.deep_link_ms {
            self.deep_link = None;
            self.end_deep_link();
            crate::waiting_cards::highlight(&id, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEEP_LINK_POLL).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// The deep link settled: the list follows again from where it is.
    pub(super) fn end_deep_link(&mut self) {
        self.deep_link_page = None;
        self.deep_link_mark = None;
        self.chat.pin(false);
    }

    /// EXP-1294 — `sessions.answer` for a card's row. The card locks at once
    /// (the host's `question_resolved` settles it); a refusal unlocks it
    /// with the usual "Couldn't answer the question" toast.
    pub(super) fn answer_via_server(
        &mut self,
        key: &str,
        keys: Vec<String>,
        labels: Vec<String>,
        input: api::sessions::AnswerInput,
        item_id: FeedItemId,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            crate::action_error::failed_action("answer", "the question", None, cx);
            return;
        };
        self.feed.note_answer_sent(key, keys, labels);
        self.last_activity = std::time::Instant::now();
        self.picked.remove(key);
        self.answer_cursor = None;
        self.answer_cursor_for = None;
        if self.inline.as_ref().is_some_and(|inline| inline.item == item_id) {
            self.inline = None;
        }
        if self.editing_step == Some(item_id) {
            self.editing_step = None;
        }
        let key = key.to_string();
        let plan = crate::sealing::plan_answer(&input.message_id, cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::sealing::answer_blocking(&trpc, &input, &plan) })
                .await;
            let Err(err) = result else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.feed.fail_answer(&key);
                crate::action_error::failed_action_err("answer", "the question", &err, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    // ── EXP-788/EXP-820: the answer panel's keyboard ───────────────────────
    //
    // A pending card is answered IN PLACE: its options are a numbered list,
    // and while no text field holds the keyboard the digits 1-9, ↑/↓ and Enter
    // drive it. The composer is hidden while a card is pending (EXP-820), so
    // the captures live on the view's root and the view itself takes focus on
    // that edge. Free text is typed into the option row's own inline field
    // ([`InlineAnswer`]); an `<ask>` stepper advances on its own — the next
    // step is simply the next pending card — and an answered step can be
    // re-opened while the ask is still open ([`Self::editing_card_id`]).

    /// Whether this viewer may answer at all: a live, connected, unended run
    /// it is not merely replaying.
    pub(super) fn answerable_run(&self) -> bool {
        self.phase == ViewerPhase::Live
            && self.connected
            && !self.row_ended()
            && !self.source.read_only()
    }

    /// The card the keyboard targets: the re-opened step while one is open,
    /// else the newest answerable, unlocked card on a live, connected run.
    /// `None` = nothing is pending.
    pub(super) fn pending_card_id(&self) -> Option<FeedItemId> {
        if !self.answerable_run() {
            return None;
        }
        if let Some(editing) = self.editing_card_id() {
            return Some(editing);
        }
        self.feed
            .items()
            .iter()
            .rev()
            .find(|item| {
                self.active.contains(&item.id)
                    && !self.is_answer_locked(item)
                    // #NEW-146: a frame drawn as the posted elicitation card
                    // answers only through it (never a bare digit Submit).
                    && !item.question().is_some_and(|card| self.elicitation_row(card).is_some())
            })
            .map(|item| item.id)
    }

    pub(super) fn pending_card(&self) -> Option<&FeedItem> {
        let id = self.pending_card_id()?;
        self.feed.items().iter().find(|item| item.id == id)
    }

    /// EXP-820: the answered step being edited, if it still can be — the
    /// row exists, it is a resolved (not dismissed) step of an ask that is
    /// still OPEN ([`ask_complete`]), and this run is answerable.
    pub(super) fn editing_card_id(&self) -> Option<FeedItemId> {
        let id = self.editing_step?;
        if !self.answerable_run() {
            return None;
        }
        let item = self.feed.items().iter().find(|item| item.id == id)?;
        let card = item.question()?;
        let ask_id = card.ask_id.as_deref()?;
        (card.resolved && !card.dismissed && !self.ask_complete_for(ask_id)).then_some(id)
    }

    /// [`ask_complete`] over every card of one ask in the feed.
    pub(super) fn ask_complete_for(&self, ask_id: &str) -> bool {
        let items: Vec<&FeedItem> = self
            .feed
            .items()
            .iter()
            .filter(|item| item.question().is_some_and(|card| card.ask_id.as_deref() == Some(ask_id)))
            .collect();
        ask_complete(&items)
    }

    /// Whether an answered step may be re-opened: the ask is open, the run
    /// answerable, and the step's own answer has landed (a step whose first
    /// answer is still in flight is not a step yet).
    pub(super) fn step_editable(&self, item: &FeedItem) -> bool {
        let Some(card) = item.question() else {
            return false;
        };
        let Some(ask_id) = card.ask_id.as_deref() else {
            return false;
        };
        card.resolved
            && !card.dismissed
            && self.answerable_run()
            && !self.ask_complete_for(ask_id)
    }

    /// The keyboard drives the card only while no text field wants the keys
    /// ([`keyboard_drives_card`]).
    pub(super) fn keyboard_answers(&self, cx: &App) -> bool {
        keyboard_drives_card(
            self.pending_card_id().is_some(),
            self.inline.is_some(),
            self.composer_visible(),
            self.input.read(cx).value().trim().is_empty(),
            self.slash.is_some(),
        )
    }

    /// The highlighted option on the pending card, or `None` when the
    /// highlight was set on a card that is no longer pending.
    pub(super) fn answer_cursor_on(&self, card: FeedItemId) -> Option<usize> {
        (self.answer_cursor_for == Some(card))
            .then_some(self.answer_cursor)
            .flatten()
    }

    pub(super) fn move_answer_cursor(&mut self, delta: isize, cx: &mut gpui::Context<Self>) {
        let Some(item) = self.pending_card() else {
            return;
        };
        let (id, len) = (item.id, item.question().map_or(0, |card| card.options.len()));
        if len == 0 {
            return;
        }
        let next = match self.answer_cursor_on(id) {
            Some(at) => (at as isize + delta).rem_euclid(len as isize) as usize,
            None if delta < 0 => len - 1,
            None => 0,
        };
        self.answer_cursor = Some(next);
        self.answer_cursor_for = Some(id);
        cx.notify();
    }

    /// Activate option `index` of the pending card from the keyboard: a
    /// multi-select toggles it into the picks (and parks the highlight on
    /// it), anything else goes through [`Self::pick_option`].
    pub(super) fn activate_option(&mut self, index: usize, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(item) = self.pending_card() else {
            return;
        };
        let item_id = item.id;
        let multi = item.question().is_some_and(|card| card.multi_select);
        self.pick_option(item_id, index, window, cx);
        if multi {
            self.answer_cursor = Some(index);
            self.answer_cursor_for = Some(item_id);
            cx.notify();
        }
    }

    /// The ONE option activation (click, digit, Enter on the highlight): a
    /// multi-select toggles the pick; a free-text row and a plan card's
    /// reject row OPEN their inline field (EXP-820) instead of sending; any
    /// other option is the answer.
    pub(super) fn pick_option(
        &mut self,
        item_id: FeedItemId,
        index: usize,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(item) = self.feed.items().iter().find(|item| item.id == item_id) else {
            return;
        };
        let (Some(card), Some(key)) = (item.question(), answer_key(item)) else {
            return;
        };
        let Some(option) = card.options.get(index) else {
            return;
        };
        let (option_key, option_label) = (option.key.clone(), option.label.clone());
        if card.multi_select {
            let picks = self.picked.entry(key).or_default();
            match picks.iter().position(|pick| *pick == option_key) {
                Some(at) => {
                    picks.remove(at);
                }
                None => picks.push(option_key),
            }
            cx.notify();
            return;
        }
        if let Some(placeholder) = inline_placeholder(card, index) {
            self.open_inline(item_id, option_key, placeholder, window, cx);
            return;
        }
        self.answer(item_id, vec![option_key], vec![option_label], None, None, cx);
    }

    /// Submit a multi-select card's picks (the "Submit" button, and Enter
    /// with nothing highlighted).
    pub(super) fn submit_picks(&mut self, item_id: FeedItemId, cx: &mut gpui::Context<Self>) {
        let Some(item) = self.feed.items().iter().find(|item| item.id == item_id) else {
            return;
        };
        let (Some(card), Some(key)) = (item.question(), answer_key(item)) else {
            return;
        };
        let picked = self.picked.get(&key).cloned().unwrap_or_default();
        if picked.is_empty() {
            return;
        }
        let labels: Vec<String> = card
            .options
            .iter()
            .filter(|option| picked.contains(&option.key))
            .map(|option| option.label.clone())
            .collect();
        self.answer(item_id, picked, labels, None, None, cx);
    }

    pub(super) fn on_answer_up(&mut self, _: &input::MoveUp, _: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.keyboard_answers(cx) {
            self.move_answer_cursor(-1, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn on_answer_down(
        &mut self,
        _: &input::MoveDown,
        _: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.keyboard_answers(cx) {
            self.move_answer_cursor(1, cx);
            cx.stop_propagation();
        }
    }

    /// Enter with a card pending and no field holding the keys: the
    /// highlighted option, or a multi-select's picks. With nothing
    /// highlighted and nothing picked it does nothing.
    pub(super) fn on_answer_enter(
        &mut self,
        action: &input::Enter,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if action.shift || !self.keyboard_answers(cx) {
            return;
        }
        cx.stop_propagation();
        self.enter_pending(window, cx);
    }

    /// The Enter half of the card keyboard, shared by the `input::Enter`
    /// action (a field is focused) and the raw key (the view is).
    pub(super) fn enter_pending(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(item) = self.pending_card() else {
            return;
        };
        let id = item.id;
        let multi = item.question().is_some_and(|card| card.multi_select);
        match self.answer_cursor_on(id) {
            Some(index) => self.activate_option(index, window, cx),
            None if multi => self.submit_picks(id, cx),
            None => {}
        }
    }

    /// The digits: `1`-`9` pick the option at that position (unmodified —
    /// ⌘1 is the window's, and a shifted digit is punctuation). EXP-820:
    /// with the composer hidden no `input::*` action fires, so ↑/↓/Enter
    /// arrive here as raw keys too.
    pub(super) fn on_answer_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if !self.keyboard_answers(cx) {
            return;
        }
        if let Some(index) = answer_digit(&event.keystroke) {
            let options = self
                .pending_card()
                .and_then(FeedItem::question)
                .map_or(0, |card| card.options.len());
            if index >= options {
                return;
            }
            cx.stop_propagation();
            self.activate_option(index, window, cx);
            return;
        }
        // A focused field turns these into `input::*` actions before any key
        // listener runs, so reaching here means the view holds the keys.
        if self.composer_visible() {
            return;
        }
        let modifiers = &event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function {
            return;
        }
        match event.keystroke.key.as_str() {
            "up" => {
                cx.stop_propagation();
                self.move_answer_cursor(-1, cx);
            }
            "down" => {
                cx.stop_propagation();
                self.move_answer_cursor(1, cx);
            }
            "enter" if !modifiers.shift => {
                cx.stop_propagation();
                self.enter_pending(window, cx);
            }
            _ => {}
        }
    }

    // ── EXP-820: the inline free-text field ────────────────────────────────

    /// Open the inline field under option `option_key` of `item_id` (closing
    /// any other) and give it the keyboard.
    pub(super) fn open_inline(
        &mut self,
        item_id: FeedItemId,
        option_key: String,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if let Some(state) = self
            .inline
            .as_ref()
            .filter(|inline| inline.item == item_id && inline.option_key == option_key)
            .map(|inline| inline.state.clone())
        {
            state.update(cx, |state, cx| state.focus(window, cx));
            return;
        }
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscription = cx.subscribe_in(&state, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { shift: false, .. } => this.send_inline(window, cx),
            // The Send button's enabled state follows the draft.
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        state.update(cx, |state, cx| state.focus(window, cx));
        self.inline = Some(InlineAnswer { item: item_id, option_key, state, _subscription: subscription });
        cx.notify();
    }

    /// Collapse the inline field (Escape) and hand the keys back to the view.
    pub(super) fn close_inline(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.inline.take().is_some() {
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
    }

    pub(super) fn on_inline_escape(
        &mut self,
        _: &input::Escape,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.inline.is_some() {
            cx.stop_propagation();
            self.close_inline(window, cx);
        }
    }

    /// Send the inline field. A question's free-text row answers with the
    /// typed text as the option's label (empty never sends). A plan card's
    /// reject row answers with the reject option and THEN sends the text as
    /// an ordinary steer message — with nothing typed it is a plain reject.
    pub(super) fn send_inline(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(inline) = self.inline.as_ref() else {
            return;
        };
        let (item_id, option_key) = (inline.item, inline.option_key.clone());
        // The web input caps at 4000 chars; gpui-component's has no
        // maxLength, so the cap lands here (the relay rejects longer).
        let text: String = inline
            .state
            .read(cx)
            .value()
            .trim()
            .chars()
            .take(FREE_TEXT_MAX)
            .collect();
        let Some(item) = self.feed.items().iter().find(|item| item.id == item_id) else {
            self.close_inline(window, cx);
            return;
        };
        let Some(card) = item.question() else {
            return;
        };
        let Some((index, option)) = card
            .options
            .iter()
            .enumerate()
            .find(|(_, option)| option.key == option_key)
        else {
            self.close_inline(window, cx);
            return;
        };
        let plan_reject = is_plan_reject(card, index);
        let option_label = option.label.clone();
        if plan_reject {
            let feedback = (!text.is_empty()).then(|| text.clone());
            self.answer(item_id, vec![option_key], vec![option_label], None, feedback, cx);
        } else {
            if text.is_empty() {
                return;
            }
            self.answer(item_id, vec![option_key], vec![text.clone()], Some(text.clone()), None, cx);
        }
        // `answer` dropped the field once the answer went out; a refused send
        // (not connected) keeps it — and its text — for a retry.
        if self.inline.is_some() {
            return;
        }
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }
}
