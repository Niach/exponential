//! Rendering asks: the stepper card, its steps, prompts and options.

use super::*;

impl SteerSessionView {
    /// One `askId` group as a stepper card: the answered steps (re-openable
    /// while the ask is open, EXP-820), then the current one — or, while a
    /// next step is still owed, the waiting line.
    pub(super) fn render_ask(
        &self,
        _id: FeedItemId,
        items: &[&FeedItem],
        active: &HashSet<FeedItemId>,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        // #NEW-146: a one-step ask of an elicitation = THE posted card.
        if let [item] = items {
            if let Some(card) = item.question().and_then(|card| self.render_elicitation_frame(card, window, cx)) {
                return card;
            }
        }
        let muted = cx.theme().muted_foreground;
        let complete = ask_complete(items);
        // The re-opened step, if it is one of THIS ask's rows.
        let editing = self
            .editing_card_id()
            .filter(|id| items.iter().any(|item| item.id == *id));
        let answered: Vec<&&FeedItem> = items
            .iter()
            .filter(|item| item.question().is_some_and(|card| card.resolved) || self.is_answer_locked(item))
            .collect();
        let current =
            items.iter().find(|item| !item.question().is_some_and(|card| card.resolved) && !self.is_answer_locked(item));
        let numbered: Vec<&&FeedItem> =
            items.iter().filter(|item| item.question().and_then(|card| card.index).is_some()).collect();
        let total =
            numbered.first().and_then(|item| item.question().and_then(|card| card.total)).unwrap_or(numbered.len() as u32);
        let submit_step = current.map(|item| item.question().and_then(|card| card.index).is_none()).unwrap_or(false);
        let header = current
            .and_then(|item| item.question().and_then(|card| card.header.clone()))
            .or_else(|| items.first().and_then(|item| item.question().and_then(|card| card.header.clone())))
            .unwrap_or_else(|| if submit_step { "Review answers".to_string() } else { "Question".to_string() });
        let counter =
            ask_counter(current.filter(|_| !submit_step).and_then(|item| item.question().and_then(|card| card.index)), total);

        // EXP-698/1191: the stepper wears the SAME card as `render_question`
        // (web `AskCard`): the glyph beside one column of steps.
        let mut card = v_flex().w_full().min_w_0();
        for item in answered {
            if editing == Some(item.id) {
                card = card.child(self.render_editing_step(item, active, window, cx));
                continue;
            }
            card = card.child(self.render_answered_step(item, !complete, cx));
        }
        match current {
            // EXP-820: while an earlier step is re-opened, the current one
            // folds into a muted row; clicking it comes back.
            Some(item) if editing.is_some() => {
                let text = item.question().map(|card| card.text.clone()).unwrap_or_default();
                card = card.child(
                    h_flex()
                        .id(("steer-step-current", item.id as usize))
                        .role(gpui::Role::Button)
                        .aria_label(SharedString::from(text.clone()))
                        .mt_1()
                        .w_full()
                        .min_w_0()
                        .gap_1p5()
                        .items_center()
                        .py_1()
                        .text_xs()
                        .text_color(muted)
                        .cursor_pointer()
                        .rounded(px(theme::tokens::radius::SM))
                        .hover(|this| this.bg(theme::tokens::glass::FILL_ROW.to_hsla()))
                        .child(Icon::new(registry::UI_CHEVRON_RIGHT).xsmall().text_color(muted))
                        .child(div().flex_1().min_w_0().truncate().child(SharedString::from(text)))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.stop_editing(window, cx);
                        })),
                );
            }
            Some(item) => {
                let text = item.question().map(|card| card.text.clone()).unwrap_or_default();
                card = card.child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .mt_1p5()
                        .child(self.render_card_body(item.id, &text, false, window, cx))
                        .child(self.render_prompt(item, active, submit_step, false, window, cx)),
                );
            }
            // EXP-820: the spinner only while a next step is actually owed —
            // a finished ask is just its answered rows.
            None if !complete => {
                card = card.child(
                    h_flex()
                        .mt_2()
                        .gap_1p5()
                        .items_center()
                        .child(Spinner::new().icon(crate::icons::registry::UI_LOADING).xsmall())
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child("Waiting for the next question…"),
                        ),
                );
            }
            None => {}
        }
        ask_card(false, Some(SharedString::from(header)), counter, card, cx)
    }

    /// EXP-820: the re-opened step — its prompt and options, answerable
    /// again, with the recorded answer drawn as the pick and a way back.
    pub(super) fn render_editing_step(
        &self,
        item: &FeedItem,
        active: &HashSet<FeedItemId>,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let text = item.question().map(|card| card.text.clone()).unwrap_or_default();
        v_flex()
            .w_full()
            .min_w_0()
            .mt_1p5()
            .child(ask_body_text(cx).child(self.render_body_folding(item.id, &text, true, cx)))
            .child(self.render_prompt(item, active, false, true, window, cx))
            .child(
                div().mt_1p5().child(
                    Button::new(("steer-step-back", item.id as usize))
                        .ghost()
                        .cursor_pointer()
                        .xsmall()
                        .text_color(cx.theme().muted_foreground)
                        .label("Back to current step")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.stop_editing(window, cx);
                        })),
                ),
            )
            .into_any_element()
    }

    /// EXP-820: re-open an answered step (its ask must still be open).
    pub(super) fn start_editing(
        &mut self,
        item_id: FeedItemId,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.editing_step = Some(item_id);
        self.answer_cursor = None;
        self.answer_cursor_for = None;
        self.close_inline(window, cx);
        // The keyboard follows the re-opened step.
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(super) fn stop_editing(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.editing_step = None;
        self.answer_cursor = None;
        self.answer_cursor_for = None;
        self.close_inline(window, cx);
        cx.notify();
    }

    /// One answered (or in-flight) step as a line: check, question, answer.
    /// `open` = the ask is still open, so a resolved step is clickable to
    /// change its answer (EXP-820) and wears the edit glyph to say so.
    pub(super) fn render_answered_step(
        &self,
        item: &FeedItem,
        open: bool,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let card = item.question();
        let dismissed = card.is_some_and(|card| card.dismissed);
        // The freshest answer wins: a re-sent one is in the lock state until
        // its `question_resolved` rewrites the card.
        let in_flight = answer_key(item)
            .and_then(|key| self.feed.answer_state(&key))
            .filter(|state| state.is_locked())
            .map(|state| state.labels.join(", "))
            .filter(|labels| !labels.is_empty());
        let answer = in_flight
            .or_else(|| card.and_then(|card| card.answer.clone()))
            .unwrap_or_else(|| domain::plan_card::copy().answered.clone());
        let editable = open && self.step_editable(item);
        let item_id = item.id;
        let step_label = SharedString::from(card.map(|card| card.text.clone()).unwrap_or_default());
        h_flex()
            .id(("steer-step", item_id as usize))
            .w_full()
            .min_w_0()
            .gap_1p5()
            .items_center()
            .py_1()
            .text_xs()
            .when(editable, |this| {
                this.role(gpui::Role::Button)
                    .aria_label(step_label)
                    .cursor_pointer()
                    .rounded(px(theme::tokens::radius::SM))
                    .hover(|this| this.bg(theme::tokens::glass::FILL_ROW.to_hsla()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.start_editing(item_id, window, cx);
                    }))
            })
            .child(
                Icon::new(if dismissed {
                    registry::UI_CLOSE
                } else {
                    registry::UI_CHECK
                })
                .xsmall()
                .text_color(if dismissed {
                    muted
                } else {
                    theme::tokens::GREEN.to_hsla()
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(muted)
                    .child(SharedString::from(
                        card.map(|card| card.text.clone()).unwrap_or_default(),
                    )),
            )
            .child(div().max_w(px(200.)).truncate().child(SharedString::from(if dismissed {
                "Dismissed".to_string()
            } else {
                answer
            })))
            .when(editable, |this| this.child(Icon::new(registry::UI_EDIT).xsmall().text_color(muted)))
            .into_any_element()
    }

    /// A card's body: the folding chat body (a plan never folds: a
    /// read-only reader sees it whole, EXP-738).
    pub(super) fn render_card_body(
        &self,
        id: FeedItemId,
        text: &str,
        plan: bool,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let _ = window;
        ask_body_text(cx).child(self.render_body_folding(id, text, !plan, cx)).into_any_element()
    }

    /// A standalone question / plan-approval card.
    pub(super) fn render_question(
        &self,
        item: &FeedItem,
        active: &HashSet<FeedItemId>,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let Some(card) = item.question() else {
            return div().into_any_element();
        };
        // #NEW-146: a third-party MCP server's elicitation draws THE posted
        // card, never the frame's bare options.
        if let Some(posted) = self.render_elicitation_frame(card, window, cx) {
            return posted;
        }
        let heading = if card.plan_mode {
            Some(SharedString::from(domain::ask_dock::ASK_DOCK.copy.plan_ready.clone()))
        } else {
            card.header.clone().map(SharedString::from)
        };
        // EXP-698/1191: the shared `AskCard` — neutral glass chrome, only the
        // glyph and the heading carry the accent (primary for a ready plan,
        // yellow for a question).
        let body = v_flex()
            .w_full()
            .min_w_0()
            .child(self.render_card_body(item.id, &card.text, card.plan_mode, window, cx))
            .child(self.render_prompt(item, active, false, false, window, cx));
        // #EXP-1561: a WAITING engine ask the reader may answer carries THE
        // × (its row dismissed, the device declines the ask); #EXP-1562: the
        // card a waiting chip scrolled to wears the ring.
        let waiting = !card.resolved && !self.is_answer_locked(item) && active.contains(&item.id) && self.answerable_run();
        let highlighted = crate::waiting_cards::highlighted_id(cx).map(str::to_string);
        let message_id = (waiting || highlighted.is_some()).then(|| self.card_message_id(card, cx)).flatten();
        let dismiss = message_id.as_deref().filter(|_| waiting).map(|message_id| {
            let item_id = item.id;
            let this = cx.entity().downgrade();
            crate::waiting_cards::dismiss_button_with(
                message_id,
                move |_, cx| {
                    let _ = this.update(cx, |this, cx| this.dismiss(item_id, cx));
                },
                cx,
            )
        });
        let card = ask_card_chrome_with(card.plan_mode, heading, None, None, dismiss, body, cx);
        match message_id {
            Some(message_id) => crate::waiting_cards::ringed(card, &message_id, cx).into_any_element(),
            None => card.into_any_element(),
        }
    }

    /// The interactive half of a card (EXP-788): the options as a numbered
    /// list of full-width buttons, a multi-select's Submit, the lock and the
    /// resolution line. EXP-820: a free-text row (and a plan's reject row)
    /// unfolds its own inline field ([`Self::render_inline_answer`]) — the
    /// composer is hidden while the card is pending. `editing` renders a
    /// RESOLVED step as answerable again (the re-opened stepper step).
    pub(super) fn render_prompt(
        &self,
        item: &FeedItem,
        active: &HashSet<FeedItemId>,
        submit_step: bool,
        editing: bool,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let Some(card) = item.question() else {
            return div().into_any_element();
        };
        let key = card.question_id.clone();
        let state = self.feed.answer_state(&key);
        let locked = state.is_some_and(|state| state.is_locked());
        let errored = state.is_some_and(|state| state.status == AnswerStatus::Error);

        if card.resolved && !editing {
            return ask_resolved_line(card.answer.as_deref(), card.dismissed, cx);
        }

        // A re-opened step still carries its first answer's lock state; that
        // lock is history (see `answer`), not a reason to show "Answering…".
        if locked && !editing {
            let labels = state.map(|state| state.labels.join(", ")).unwrap_or_default();
            return h_flex()
                .gap_1p5()
                .items_center()
                .mt_2()
                .text_xs()
                .text_color(muted)
                .child(Spinner::new().icon(crate::icons::registry::UI_LOADING).xsmall())
                .child(SharedString::from(domain::plan_card::copy().answering.clone()))
                .when(!labels.is_empty(), |this| {
                    this.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(cx.theme().foreground)
                            .child(SharedString::from(labels)),
                    )
                })
                .into_any_element();
        }

        let answerable = (editing || active.contains(&item.id)) && self.answerable_run();
        if !answerable {
            let note = if card.plan_mode {
                "Waiting for approval. You're viewing read-only."
            } else {
                "Waiting for an answer. You're viewing read-only."
            };
            return v_flex()
                .mt_2()
                .gap_0p5()
                .children(card.options.iter().enumerate().map(|(index, option)| {
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .text_xs()
                        .text_color(muted)
                        .when(index < 9, |this| {
                            this.child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(theme::terminal::FONT_FAMILY)
                                    .child(SharedString::from((index + 1).to_string())),
                            )
                        })
                        .child(div().min_w_0().truncate().child(SharedString::from(option.label.clone())))
                }))
                .child(div().text_xs().text_color(muted).child(note))
                .into_any_element();
        }

        let picked = self.picked.get(&key).cloned().unwrap_or_default();
        // EXP-820: the re-opened step shows its recorded answer as the pick.
        let recorded = editing.then(|| card.answer.clone()).flatten();
        let promote_first = card.plan_mode || submit_step;
        let item_id = item.id;
        let cursor = self.answer_cursor_on(item_id);
        let inline = self
            .inline
            .as_ref()
            .filter(|inline| inline.item == item_id);
        let mut options = v_flex().mt_2().w_full().min_w_0().gap_1();
        for (index, option) in card.options.iter().enumerate() {
            let inline_here = inline.filter(|inline| inline.option_key == option.key);
            options = options.child(self.render_option(
                item_id,
                promote_first && index == 0,
                submit_step && index == 0,
                option,
                picked.contains(&option.key)
                    || recorded.as_deref() == Some(option.label.as_str())
                    || inline_here.is_some(),
                index,
                cursor == Some(index),
                cx,
            ));
            if let Some(inline) = inline_here {
                options = options.child(self.render_inline_answer(
                    inline,
                    is_plan_reject(card, index),
                    window,
                    cx,
                ));
            }
        }

        let mut column = v_flex().w_full().min_w_0().child(options);
        if card.multi_select {
            column = column.child(
                div().mt_1p5().child(
                    Button::new(("steer-answer-submit", item_id as usize))
                        .with_variant(ButtonVariant::Secondary)
                        .cursor_pointer()
                        .xsmall()
                        .label("Submit")
                        .disabled(picked.is_empty())
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            cx.stop_propagation();
                            this.submit_picks(item_id, cx);
                        })),
                ),
            );
        }
        if errored {
            column = column.child(
                div()
                    .mt_1p5()
                    .text_xs()
                    .text_color(theme::tokens::YELLOW.to_hsla())
                    .child("No confirmation from the desktop. Pick again to retry."),
            );
        }
        column.into_any_element()
    }

    /// EXP-820: the inline free-text field under its option row — the glass
    /// text field plus the composer's round Send. `always_sendable` is the
    /// plan reject row, where an empty send is a plain reject; a question's
    /// free-text row needs text.
    pub(super) fn render_inline_answer(
        &self,
        inline: &InlineAnswer,
        always_sendable: bool,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let has_text = !inline.state.read(cx).value().trim().is_empty();
        let send = crate::composer::composer_submit_kind(
            ("steer-inline-send", inline.item as usize),
            crate::composer::SubmitKind::Send,
            !always_sendable && !has_text,
            cx,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.send_inline(window, cx);
        }));
        ask_inline_field(&inline.state, send, window, cx)
            .key_context("SteerInlineAnswer")
            .capture_action(cx.listener(Self::on_inline_escape))
            .into_any_element()
    }

    /// One option row (EXP-788): a full-width button carrying its label,
    /// under it its description, and its number key chip at the right end
    /// (EXP-1191, web parity). EXP-820
    /// styleguide: NO blue. The promoted option (a plan card's "Yes", the
    /// stepper's submit) is the app's PRIMARY button; a picked row (a
    /// multi-select pick, the recorded answer of a re-opened step, the row
    /// whose inline field is open) is the glass active fill under the active
    /// stroke; the keyboard highlight is the strong stroke on the hairline,
    /// so ↑/↓ read as a cursor and not as a second selection.
    #[allow(clippy::too_many_arguments)] // one call site; every flag is a render decision
    pub(super) fn render_option(
        &self,
        item_id: FeedItemId,
        primary: bool,
        submit_label: bool,
        option: &QuestionOption,
        picked: bool,
        index: usize,
        highlighted: bool,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let label = if submit_label {
            "Submit answers".to_string()
        } else {
            option.label.clone()
        };
        ask_option_button(
            ("steer-option", item_id as usize * 64 + index),
            label,
            option.description.clone(),
            primary,
            picked,
            highlighted,
            index,
            cx,
        )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.pick_option(item_id, index, window, cx);
            }))
            .into_any_element()
    }
}
