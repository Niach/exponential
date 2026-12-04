//! The view's root: focus, the call view, `Render`, `Drop`.

use super::*;

impl Focusable for SteerSessionView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SteerSessionView {
    /// #EXP-1943 (session-card.json `callView`): a call session's own
    /// screen (its summary, its spoken turns), `None` for any other session.
    pub(super) fn call_view(&mut self, window: &Window, cx: &mut gpui::Context<Self>) -> Option<gpui::Div> {
        let row = self.row.clone().filter(domain::session_tree::is_call_session)?;
        let store = sync::Store::try_global(cx)?;
        let chat = row
            .parent_id
            .as_deref()
            .and_then(|parent| store.collections().sessions.read(cx).get(parent).cloned());
        let agent = chat
            .as_ref()
            .and_then(|chat| chat.agent_id.as_deref())
            .and_then(|agent| crate::session_data::agent_def(agent, cx));
        let agent_name = agent.as_ref().and_then(|agent| agent.name.clone()).unwrap_or_default();
        let messages = crate::session_data::messages_of_session(&self.session_id, cx);
        let refs: Vec<&domain::rows::MessageRow> = messages.iter().collect();
        let offset = chrono::Local::now().offset().local_minus_utc() / 60;
        let view = domain::session_tree::call_view(&row, &refs, &agent_name, crate::session_data::now_ms(), offset);
        let times: HashMap<String, String> = messages
            .iter()
            .map(|message| (message.id.clone(), crate::session_chat::clock(message.created_at.as_deref())))
            .collect();
        let time = move |id: &str| times.get(id).cloned().unwrap_or_default();
        let call_agent = crate::call_view::CallAgent {
            icon: agent.as_ref().and_then(|agent| agent.icon.clone()),
            color: agent.as_ref().and_then(|agent| agent.color.clone()),
        };
        let body = crate::call_view::call_view_body(&view, true, &call_agent, &time, &self.images, !row.is_ended(), window, cx);
        Some(
            v_flex().size_full().min_h_0().min_w_0().child(
                div()
                    .id(SharedString::from(format!("call-view-scroll-{}", self.session_id)))
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(crate::work_header::CHAT_COLUMN_W))
                            .mx_auto()
                            .px(px(crate::work_header::WORK_GUTTER))
                            .py_4()
                            .child(body),
                    ),
            ),
        )
    }
}

impl Render for SteerSessionView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "SteerSessionView").entered();
        // #EXP-1943: a call session opens as THE call view.
        if let Some(view) = self.call_view(window, cx) {
            return view;
        }
        // EXP-776: the transcript list learns what changed since the last
        // frame here, before anything reads the cached projection.
        self.sync_list(cx);
        // #NEW-54: an utterance push to talk could not send waits in this
        // chat's composer (the member's conversation with the voice agent).
        if let Some(unsent) = crate::talk_host::take_unsent(&self.session_id, cx) {
            let draft = restore_unread_to_draft(&self.input.read(cx).value(), &unsent);
            self.input.update(cx, |state, cx| state.set_value(draft, window, cx));
        }
        self.dev_scroll_to_script_card(window);
        self.dev_type_composer_text(window, cx);
        self.take_find_request(window, cx);
        let find_bar = self.render_find_bar(window, cx);
        self.sync_card_focus(window, cx);
        // EXP-789: the subagent strip sits between the header and the feed.
        let strip = {
            let _span = tracing::trace_span!("steer.strip").entered();
            self.render_subagent_strip(cx)
        };
        // N-11 (owner 2026-10-24): no status row over the transcript; the
        // live "Working…" row at its bottom is the one working signal.
        // N-12: THE Dock (the waiting cards, THE Queue, the queued messages,
        // the banners, then THE composer) sits under the transcript; the
        // transcript is the ONE scroll region and ENDS at the band's top
        // edge (#EXP-1782: clipped there, no fade, nothing behind the band).
        let (dock, sheet) = {
            let _span = tracing::trace_span!("steer.dock").entered();
            self.render_session_dock(window, cx)
        };
        let composer_visible = self.composer_visible();
        let feed = {
            let _span = tracing::trace_span!("steer.feed").entered();
            self.render_feed(window, cx)
        };
        let width_probe = self.view_width.clone();
        let jump = self.render_jump_to_bottom(!self.feed.is_empty() || !self.synced_tail.is_empty(), composer_visible, cx);
        let conversation = v_flex()
            .flex_1()
            .h_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .children(strip)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    // EXP-1228: the transcript's right-click menu. A div
                    // listener fires after its children's, so an image or
                    // media tile's own menu claims the press first
                    // (`controls::claim_right_click`).
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(Self::on_feed_context_menu),
                    )
                    .child(feed)
                    .children(dock)
                    .child(jump)
                    .children(sheet),
            );
        v_flex()
            .key_context(chat_find::KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &FindInChat, window, cx| this.open_find(window, cx)))
            .children(find_bar)
            // EXP-820: the card keyboard lives on the ROOT — it has to work
            // with the composer hidden (a card pending) and while the
            // composer or the inline field is focused (both are descendants;
            // the handlers yield to a field that wants the keys).
            .capture_action(cx.listener(Self::on_answer_up))
            .capture_action(cx.listener(Self::on_answer_down))
            .capture_action(cx.listener(Self::on_answer_enter))
            .capture_key_down(cx.listener(Self::on_answer_key_down))
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .min_w_0()
                    .child(
                        // Deliberately NOT `h_flex` — its `items_center`
                        // would size the child to its content rather than to
                        // the full height.
                        div()
                            .flex()
                            .flex_col()
                            .size_full()
                            .min_w_0()
                            .min_h_0()
                            .child(conversation),
                    )
                    // The view's width, read back for the next frame's bubble
                    // cap — the canvas paints nothing.
                    .child(
                        gpui::canvas(
                            move |bounds, _, _| {
                                width_probe.set(bounds.size.width);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    ),
            )
    }
}

impl Drop for SteerSessionView {
    fn drop(&mut self) {
        if let Some(handle) = self.source.handle() {
            handle.shutdown();
        }
    }
}
