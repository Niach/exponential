//! Rendering one feed item: thoughts, API errors, user messages, inline pictures.

use super::*;

impl SteerSessionView {
    pub(super) fn render_item(
        &self,
        item: &FeedItem,
        active: &HashSet<FeedItemId>,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        match &item.kind {
            FeedKind::Narration { text, at, message_id, .. } => {
                let streaming = self.phase == ViewerPhase::Live && self.feed.items().last().is_some_and(|last| last.id == item.id);
                let key = self.find_item_key(item);
                // #EXP-2071: a feed narration row is final once another row
                // of ITS OWN lane follows it or its turn ended (#EXP-2074: a
                // subagent's narration under another lane's newer rows is
                // still streaming).
                let express = NarrationRow {
                    row_key: domain::chat_express::feed_row_key(&self.session_id, message_id.as_deref(), item.seq.unwrap_or(item.id)),
                    message_id: None,
                    is_final: self.narration_final(item.id),
                };
                self.render_narration(item.id, text.clone(), *at, streaming, key.as_deref(), express, window, cx)
            }
            // Session 58cb32df (chats.json TRANSCRIPT): a person's `/new` or
            // `/compact` line is THE divider pill, never a bubble.
            FeedKind::UserMessage { text, .. } if domain::chats::command_divider(text).is_some() => {
                let kind = domain::chats::command_divider(text).expect("matched above");
                let time = self.divider_time(item.id, kind, cx);
                crate::surface_card::divider_pill(&format!("steer-{}", item.id), kind, &time, cx)
            }
            // EXP-724: a message that IS a catalog command reads as a
            // compact pill, not a chat bubble — the agent was steered, not
            // spoken to.
            FeedKind::UserMessage { text, .. }
                if parse_command(text, self.agent()).is_some() =>
            {
                let parsed = parse_command(text, self.agent()).expect("matched above");
                h_flex()
                    .w_full()
                    .min_w_0()
                    .justify_end()
                    .pl_8()
                    .child(
                        crate::surface::glass_pill(
                            SharedString::from(format!("steer-command-{}", item.id)),
                            crate::surface::PillSize::Sm,
                            crate::surface::PillMode::Readonly,
                            cx,
                        )
                        .max_w_full()
                        .child(Icon::new(registry::CODING_COMMAND).xsmall().text_color(muted.opacity(0.7)))
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(theme::terminal::FONT_FAMILY)
                                .child(SharedString::from(format!("/{}", parsed.command.name))),
                        )
                        .when(!parsed.args.is_empty(), |this| {
                            this.child(
                                div().min_w_0().truncate().text_color(muted).child(SharedString::from(parsed.args.clone())),
                            )
                        }),
                    )
                    .into_any_element()
            }
            // #EXP-1772: a system input (the device's `[<key>] ` tag, a
            // firing) = THE inline marker, never a bubble.
            FeedKind::UserMessage { text, .. }
                if matches!(
                    domain::transcript_grouping::feed_input(text),
                    Some(domain::transcript_grouping::FeedInput::Marker { .. })
                ) =>
            {
                let label = match domain::transcript_grouping::feed_input(text) {
                    Some(domain::transcript_grouping::FeedInput::Marker { label, .. }) => label,
                    _ => unreachable!("matched above"),
                };
                // #EXP-1873 + #FEED-317: a quiet tick (or a run of them) =
                // ONE tool-group row.
                if let Some(ticks) = self.check_ins.get(&item.id) {
                    return self.render_check_in(item.id, ticks, window, cx);
                }
                crate::surface_card::transcript_marker(SharedString::from(format!("steer-marker-{}", item.id)), &label, None, cx)
            }
            // #EXP-1943: a call's FIRST report relay = THE call card; every
            // later one of the same call draws nothing.
            FeedKind::UserMessage { .. } if self.call_fold.is_call_report(item.id) => {
                match self.call_fold.first.get(&item.id).and_then(|call| self.call_fold.card(call, crate::session_data::now_ms())) {
                    Some(card) => {
                        let open = card.session_id.clone();
                        crate::work_card::session_card_row(
                            &card,
                            Some(crate::icons::registry::UI_CHEVRON_RIGHT),
                            Some(Box::new(move |window, cx| crate::session_chat::open_session_card(&open, window, cx))),
                            cx,
                        )
                    }
                    None => div().into_any_element(),
                }
            }
            // #EXP-1736: a person's prompt = THE bubble, the viewer's own
            // (right); a session's input (`Message from …` / `Report from
            // …`) = that session's bubble (left, its body alone).
            // #EXP-1772: a RELAY (a cross-session sender) wears its name
            // above the bubble as the press; #FEED-238: it folds like every
            // bubble.
            FeedKind::UserMessage { text, at, .. } => {
                // #EXP-2741: a child's forwarded plan / question = THE origin card.
                if let Some(card) = self.render_relay_ask(item.id, window, cx) {
                    return card;
                }
                let layout = self.item_layout(item.id);
                let own = layout.map_or(true, |layout| layout.side == domain::transcript_grouping::TranscriptSide::Own);
                // #EXP-2071 (chat-express.json `inputCases`): a press the
                // device delivered = its author's bubble with the body, else
                // THE inline marker, never the raw line.
                let action = domain::chat_express::parse_action_input(text);
                if let Some((card, _)) = action.as_ref().filter(|(_, body)| body.trim().is_empty()) {
                    let author = layout.filter(|_| !own).and_then(|layout| layout.sender.as_ref()).map(|sender| sender.name.clone());
                    let label = domain::chat_express::action_marker(&card.name, author.as_deref());
                    return crate::surface_card::transcript_marker(SharedString::from(format!("steer-action-{}", item.id)), &label, None, cx);
                }
                let relay = !own && layout.and_then(|layout| layout.sender.as_ref()).is_some_and(|sender| sender.link.is_some());
                let parsed = match domain::transcript_grouping::feed_input(text) {
                    // #EXP-2741: a forwarded ask without its agent-only lines.
                    Some(domain::transcript_grouping::FeedInput::Relay { body, .. }) if !own => {
                        Some(crate::chat_tab_transcript::relay_text(body))
                    }
                    // #EXP-1990: a member's line = its body alone, on
                    // either side.
                    Some(domain::transcript_grouping::FeedInput::Member { body, .. }) => Some(body),
                    _ => action.map(|(_, body)| body),
                };
                let body = parsed.as_deref().unwrap_or(text.as_str());
                // EXP-818: a DEFINITE width — inside the EXP-787 column a
                // content-sized bubble measured at min-content and wrapped
                // every word; a left bubble's column is narrowed by the
                // avatar.
                // #FEED-239: the own avatar narrows the own column too.
                let sizes = crate::session_chat::transcript_sizes();
                let inset = sizes.avatar + sizes.avatar_gap;
                let name = layout.filter(|layout| layout.name).and_then(|layout| layout.sender.as_ref()).map(|sender| sender.display_name());
                // A relay's name sits above the bubble, never inside it.
                let width = self.user_bubble_width(body, name.as_deref().filter(|_| !relay && !own), inset, own, window);
                crate::session_chat::message_bubble(
                    crate::session_chat::MessageBubble {
                        id: SharedString::from(format!("steer-bubble-{}", item.id)),
                        body: if relay {
                            // The line about its files is drawn small, below the text.
                            let (shown, refused) = crate::sealed_files::split_refused(body);
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap_1()
                                .when(!shown.is_empty(), |this| this.child(self.render_body_folding(item.id, shown, false, cx)))
                                .when(refused, |this| this.child(crate::sealed_files::refused_line(cx)))
                                .into_any_element()
                        } else {
                            self.render_user_message(item.id, body, self.find_item_key(item).as_deref(), cx)
                        },
                        // #EXP-1756: the bubble's `HH:mm` (transcript-grouping.json).
                        time: at.map(crate::session_chat::clock_ms).unwrap_or_default(),
                        own,
                        name,
                        link: layout.and_then(|layout| layout.sender.as_ref()).and_then(|sender| sender.link.clone()),
                        // #FEED-237: the echo of the viewer's own turn = two checks.
                        status: own.then_some(domain::message_delivery::DeliveryState::Read),
                        menu: None,
                        width: Some(width),
                        tail: layout.is_some_and(|layout| layout.tail).into(),
                    },
                    cx,
                )
            }
            // #EXP-1864 NOTICES: `Ended turn quietly` = THE inline marker on
            // its own line, never a trace beside the avatar.
            FeedKind::Tool { .. } if item.is_notice() => crate::surface_card::transcript_marker(
                SharedString::from(format!("steer-notice-{}", item.id)),
                item.notice().unwrap_or_default(),
                None,
                cx,
            ),
            // EXP-850 §3: a `Workflow` call renders as its CARD, never as a
            // tool row — the card is the row (looked up by the call's id).
            FeedKind::Tool { .. } => match self.workflow_of(item).cloned() {
                Some(workflow) => self.render_workflow_card(&workflow, Some(item), cx),
                None => self.render_tool_item(item, self.tool_row_mode(item), window, cx),
            },
            FeedKind::Permission { tool, detail } => {
                let amber = theme::tokens::YELLOW.to_hsla();
                tool_text(v_flex())
                    .w_full()
                    .min_w_0()
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .child(
                                Icon::new(registry::UI_PERMISSION)
                                    .xsmall()
                                    .text_color(amber.opacity(0.7)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(amber.opacity(0.9))
                                    .child(SharedString::from(format!("Permission · {tool}"))),
                            )
                            .when_some(detail.clone(), |this, detail| {
                                this.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        // EXP-698: the web's 11px caption
                                        // rung — a secondary detail must read
                                        // BELOW the label it hangs off.
                                        .text_2xs()
                                        .text_color(muted)
                                        .font_family(theme::terminal::FONT_FAMILY)
                                        .child(SharedString::from(detail)),
                                )
                            }),
                    )
                    .when(active.is_empty() && self.phase == ViewerPhase::Live, |this| {
                        this.child(
                            div()
                                .pl_5()
                                .text_2xs()
                                .text_color(muted)
                                .child("Approve on the desktop, or reply below to continue."),
                        )
                    })
                    .into_any_element()
            }
            FeedKind::Subagent { .. } => self.render_subagent(item.id, &[item], window, cx),
            FeedKind::Question(_) => self.render_question(item, active, window, cx),
            // EXP-724: the quiet divider a finished compaction leaves behind
            // — everything above it is context the agent no longer holds.
            // #EXP-1772: THE inline marker (every system input draws as it).
            FeedKind::Compaction => crate::surface_card::transcript_marker(
                SharedString::from(format!("steer-compacted-{}", item.id)),
                COMPACTED_LABEL,
                None,
                cx,
            ),
            FeedKind::ApiError {
                message,
                error_type,
                ..
            } => self.render_api_error_row(message, error_type.as_deref(), cx),
            FeedKind::Thought { .. } => self.render_thought(item, window, cx),
        }
    }

    /// EXP-1324: the Reasoning line — "Thinking" (shimmering) while the
    /// thought streams, "Thought for 5s" once it closed. This run's own
    /// engine kept the text, so here the line opens to it; a remote
    /// viewer's line is not expandable (the wire carries no thought text).
    pub(super) fn render_thought(&self, item: &FeedItem, window: &Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let FeedKind::Thought { thought_id, running, duration_ms, .. } = &item.kind else {
            return div().into_any_element();
        };
        let model = steer::trace::trace_reasoning(*running, *duration_ms);
        let line = TraceLine::from_model(("steer-thought", item.id as usize), &model);
        let Some(text) = self.extras.thought_text(thought_id) else {
            return div()
                .id(("session-thought-line", item.id as usize))
                .w_full()
                .child(trace_line(line, window, cx))
                .into_any_element();
        };
        let id = item.id;
        let open = self.expanded_extras.contains(&id);
        let content = open.then(|| {
            div()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .child(SharedString::from(text.trim().to_string()))
                .into_any_element()
        });
        let entity = cx.entity().downgrade();
        div()
            .id(("session-thought-line", id as usize))
            .w_full()
            .child(trace_collapsible(
                line,
                open,
                move |_, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        if !this.expanded_extras.insert(id) {
                            this.expanded_extras.remove(&id);
                        }
                        cx.notify();
                    });
                },
                content,
                window,
                cx,
            ))
            .into_any_element()
    }

    /// A transient failure the agent CLI reported inline (claude's
    /// `API Error: No response from API…`, a dropped connection, a 400): a
    /// quiet transcript ROW like narration — never a slot, never a wall, so
    /// it never reads as a rate limit. The message is PLAIN text (never
    /// markdown) and wraps; the error type trails as a muted caption.
    pub(super) fn render_api_error_row(
        &self,
        message: &str,
        error_type: Option<&str>,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let caption = error_type
            .map(|kind| kind.trim().replace('_', " "))
            .filter(|kind| !kind.is_empty());
        // ONE line, the web `ApiErrorRow`: glyph · wrapping message · the
        // error type TRAILING on the same line (never under the message).
        h_flex()
            .w_full()
            .min_w_0()
            .gap_1p5()
            .items_start()
            .text_xs()
            .child(
                div().mt(px(2.)).flex_shrink_0().child(Icon::new(registry::UI_WARNING).xsmall().text_color(danger.opacity(0.7))),
            )
            .child(div().flex_1().min_w_0().text_color(muted).child(SharedString::from(message.trim_end().to_string())))
            .when_some(caption, |this, caption| {
                this.child(
                    div()
                        .flex_shrink_0()
                        .text_color(muted.opacity(0.6))
                        .child(SharedString::from(caption)),
                )
            })
            .into_any_element()
    }

    /// EXP-698 — a sent message, with its `[Image #N]` markers rendered as
    /// PILLS instead of literal bracket text. The prose is split on the
    /// markers and flowed with them, the embed block still renders its images
    /// underneath, and clicking a pill opens THAT image (the N-th in embed
    /// order) in the lightbox.
    ///
    /// The web rule, exactly: a marker only means anything when the message
    /// actually CARRIES embeds, and only when its number names one of them.
    /// A message with no embeds, or whose every marker is out of range, takes
    /// the plain [`Self::render_body`] path — which is every message the
    /// older clients send and every one that carries no images at all — and
    /// an out-of-range marker inside a marker message stays literal prose.
    ///
    /// The runs are rendered as PLAIN TEXT, one flex-wrap row per source
    /// line, not as markdown: a marker can land inside a fenced block or a
    /// list item, and splitting markdown at that seam would render two broken
    /// halves. The web renders these messages as pre-wrap text for the same
    /// reason. (It also autolinks bare URLs; this port does not, because
    /// nothing in `crate::markdown` autolinks — `markdown/parse.rs` documents
    /// that bare URLs stay bare for tiptap parity — and inventing an autolink
    /// here would make the marker path diverge from every other body.)
    /// EXP-818: a user bubble's width — its longest source line shaped at
    /// the body size plus the bubble's padding, capped at
    /// `layout.maxWidth.wide` (transcript-grouping.json; #FEED-239 an own
    /// bubble `maxWidth.own`) of the transcript column. A bubble
    /// sized to its content wrapped every word once the EXP-787 column gave
    /// it a min-content measure; a definite width is the recorded-px
    /// pattern every wrapped text in this crate ends up on. #EXP-2075: a
    /// teammate's bubble also fits its author line (`name`, drawn inside it).
    pub(super) fn user_bubble_width(&self, text: &str, name: Option<&str>, inset: f32, own: bool, window: &Window) -> Pixels {
        let parsed = steer::image_message::parse_steer_message(text);
        let font = window.text_style().font();
        let shape = |line: &str, font: gpui::Font, size: f32| {
            let run = gpui::TextRun {
                len: line.len(),
                font,
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window.text_system().shape_line(SharedString::from(line.to_string()), px(size), &[run], None).width
        };
        let mut longest = px(0.);
        for line in parsed.text.lines() {
            let line = line.trim_end();
            if line.is_empty() {
                continue;
            }
            let width = shape(line, font.clone(), transcript::BODY_SIZE);
            if width > longest {
                longest = width;
            }
        }
        for file in &parsed.files {
            // Its chip is one line: glyph, gaps and stroke beside the name.
            let gone = file.id == crate::sealed_files::GONE_ID;
            let line = if gone { crate::attachment_markdown_preview::NOT_FOUND_COPY } else { file.name.as_str() };
            let medium = gpui::Font { weight: gpui::FontWeight::MEDIUM, ..font.clone() };
            longest = longest.max(shape(line, if gone { font.clone() } else { medium }, 12.) + px(40.));
        }
        if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
            let medium = gpui::Font { weight: gpui::FontWeight::MEDIUM, ..font.clone() };
            let width = shape(name, medium, crate::session_chat::transcript_sizes().name_size);
            if width > longest {
                longest = width;
            }
        }
        // EXP-877: the transcript column is the work column, narrowed by a
        // pane too small to hold it (`transcript_row` lays the row out at
        // `flex_basis(CHAT_COLUMN_W)` with `flex_shrink(1)`). The unmeasured
        // first frame takes the full column.
        let view = f32::from(self.view_width.get());
        let column = if view > 0. {
            view.min(crate::work_header::CHAT_COLUMN_W)
        } else {
            crate::work_header::CHAT_COLUMN_W
        } - 2. * crate::work_header::WORK_GUTTER
            - inset;
        let sizes = crate::session_chat::transcript_sizes();
        let share = if own { sizes.max_width.own } else { sizes.max_width.wide };
        let cap = px((column * share).max(USER_BUBBLE_MIN_W));
        // The bubble's 14 px both sides (`message_bubble`) + the 1px stroke
        // each side, plus 1 px so a shaped line that rounds up never wraps.
        let padded = longest + px(2. * 14. + 2. + 1.);
        if padded > cap {
            cap
        } else if padded < px(USER_BUBBLE_MIN_W) {
            px(USER_BUBBLE_MIN_W)
        } else {
            padded
        }
    }

    pub(super) fn render_user_message(
        &self,
        id: FeedItemId,
        text: &str,
        find_key: Option<&str>,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let (text, refused) = crate::sealed_files::split_refused(text);
        if refused {
            return v_flex()
                .w_full()
                .min_w_0()
                .gap_1()
                .when(!text.is_empty(), |this| this.child(self.render_user_message(id, text, find_key, cx)))
                .child(crate::sealed_files::refused_line(cx))
                .into_any_element();
        }
        let parsed = parse_steer_message(text);
        // Wave D: trailing FILE lines render as the comment card's file
        // chips under the rest of the message (never a link, never a broken
        // image); the rest takes the images-only path unchanged.
        if !parsed.files.is_empty() {
            let rest = build_steer_image_message(&parsed.text, &parsed.attachment_ids);
            let mut chips = h_flex().w_full().min_w_0().flex_wrap().gap_1();
            for (index, file) in parsed.files.iter().enumerate() {
                chips = chips.child(crate::comment_attachments::steer_file_chip(
                    SharedString::from(format!("steer-msg-file-{id}-{index}")),
                    file.id.clone(),
                    file.name.clone(),
                    cx,
                ));
            }
            return v_flex()
                .w_full()
                .min_w_0()
                .gap_1()
                .when(!rest.is_empty(), |this| this.child(self.render_user_message(id, &rest, find_key, cx)))
                .child(chips)
                .into_any_element();
        }
        let count = parsed.attachment_ids.len();
        let chips = count > 0
            && parsed
                .markers
                .iter()
                .any(|number| image_marker_in_range(*number, count));
        if !chips {
            // #EXP-1975: the viewer's own bubble is the IDE's row: it paints
            // find in chat's marks itself (the document's bubbles get theirs
            // at the push).
            let view = self.with_issue_chips(
                self.prose(SharedString::from(format!("steer-body-{id}")), text.to_string())
                    .highlight(find_key.and_then(|key| self.find_mark(key))),
                cx,
            );
            return self.fold_element(id, view.into_any_element(), false, cx);
        }
        // One row per SOURCE LINE, so a message's own line breaks survive;
        // the row wraps, so a pill sits with the words around it until the
        // line runs out.
        // EXP-787: the token prose rhythm, the same one `.chat(true)` gives
        // the markdown path — a bubble with pills must not read at a
        // different line height from one without.
        let mut column = body_text(v_flex()).w_full().min_w_0();
        for (line_number, line) in parsed.text.split('\n').enumerate() {
            let runs = split_image_markers(line, count);
            if runs.is_empty() {
                // A blank line is a paragraph break — keep it as the chat
                // rhythm's 8px gap rather than collapsing it away.
                column = column.child(div().h_2());
                continue;
            }
            let mut row = h_flex().w_full().min_w_0().flex_wrap().items_center().gap_1();
            for (index, run) in runs.into_iter().enumerate() {
                row = match run {
                    MarkerSegment::Text(body) => row.child(div().min_w_0().child(SharedString::from(body))),
                    MarkerSegment::Marker(number) => {
                        // In range by construction — `split_image_markers`
                        // folded every other number back into the prose.
                        let attachment = parsed.attachment_ids[number as usize - 1].clone();
                        let label = SharedString::from(format!("Image {number}"));
                        row.child(
                            crate::surface::glass_pill(
                                // A per-(row, run) id: an arithmetic id
                                // (`id * 16 + index`) collides as soon as one
                                // message has 16 runs.
                                SharedString::from(format!(
                                    "steer-msg-image-{id}-{line_number}-{index}"
                                )),
                                crate::surface::PillSize::Sm,
                                crate::surface::PillMode::Action,
                                cx,
                            )
                            .child(
                                Icon::new(registry::EDITOR_IMAGE)
                                    .with_size(px(crate::surface::PillSize::Sm.glyph())),
                            )
                            .child(label.clone())
                            .on_click(move |_: &ClickEvent, window, cx| {
                                crate::image_preview::open_image_preview(
                                    format!("/api/attachments/{attachment}"),
                                    label.to_string(),
                                    None,
                                    None,
                                    window,
                                    cx,
                                );
                            }),
                        )
                    }
                };
            }
            column = column.child(row);
        }
        // The embeds still render underneath — the pills REFERENCE the
        // images, they do not replace them.
        let embeds = build_steer_image_message("", &parsed.attachment_ids);
        v_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .child(column)
            .when(!embeds.is_empty(), |this| {
                this.child(
                    self.with_issue_chips(
                        crate::markdown::MarkdownView::new(
                            SharedString::from(format!("steer-msg-images-{id}")),
                            embeds,
                        )
                        .selectable(true)
                        .images(self.images.clone()),
                        cx,
                    ),
                )
            })
            .into_any_element()
    }

    /// EXP-895 — the mode row `item` renders in: [`ToolRowMode::Live`] for the
    /// ONE call still running ([`steer::feed::live_tool_row_id`], and only in a
    /// LIVE run — an ended run's trailing unsettled row is history, not a
    /// tail), [`ToolRowMode::Settled`] for every other row. A
    /// [`ToolRowMode::Nested`] row is named by its caller, never derived here.
    pub(super) fn tool_row_mode(&self, item: &FeedItem) -> ToolRowMode {
        if self.phase == ViewerPhase::Live
            && steer::feed::live_tool_row_id(self.feed.items()) == Some(item.id)
        {
            ToolRowMode::Live
        } else {
            ToolRowMode::Settled
        }
    }

    /// EXP-1172 — the inline tile a feed item carries: a SETTLED, successful
    /// call whose contract result kind is `picture` (`sessions_show`) and
    /// whose `preview.id` resolves in the run's synced results; `None` for
    /// anything else (an upload in flight included).
    pub(super) fn inline_picture_for(
        &self,
        item: &FeedItem,
        cx: &mut gpui::Context<Self>,
    ) -> Option<AnyElement> {
        let FeedKind::Tool {
            name,
            failed,
            settled,
            preview,
            ..
        } = &item.kind
        else {
            return None;
        };
        let display = steer::exp_tool_display(name, *settled)?;
        if display.result != steer::exp_tool::result::PICTURE || !*settled || *failed {
            return None;
        }
        let attachment_id = preview.as_ref()?.id.as_deref()?;
        self.render_inline_picture(item.id, attachment_id, cx)
    }

    /// EXP-1172 — the picture an `exponential_sessions_show` call filed, as
    /// ONE Results tile under its row: looked up by `attachment_id` (the
    /// call's `preview.id`) in the tree root's synced Guide, so it appears the
    /// moment the row syncs and follows a re-publish or removal. The base is
    /// [`SESSION_INLINE_TILE_HEIGHT`], fitted to the transcript column by the
    /// shared ×4 rule; the caption is the call's text, else the label; a
    /// click opens the same lightbox a Results tile does. `None` = nothing
    /// to show yet.
    pub(super) fn render_inline_picture(
        &self,
        id: FeedItemId,
        attachment_id: &str,
        cx: &mut gpui::Context<Self>,
    ) -> Option<AnyElement> {
        use domain::session_results as results;
        let entry = results::session_result_picture(
            self.guide_results.as_ref(),
            attachment_id,
        )?;
        Some(self.inline_tile(
            &entry,
            SharedString::from(format!("steer-exp-picture-{}", id as usize)),
            cx,
        ))
    }

    /// EXP-1172 — one published picture as the transcript's inline tile.
    pub(super) fn inline_tile(
        &self,
        entry: &domain::session_results::SessionResultEntry,
        id: SharedString,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        use domain::session_results as results;
        // The transcript column's content box (the work column, narrowed by
        // a pane too small for it, inside the work gutter) minus the row's
        // `pl_5` indent. The unmeasured first frame takes the full column.
        let view = f32::from(self.view_width.get());
        let column = if view > 0. {
            view.min(crate::work_header::CHAT_COLUMN_W)
        } else {
            crate::work_header::CHAT_COLUMN_W
        } - 2. * crate::work_header::WORK_GUTTER;
        let height = results::session_result_tile_height_fitting_from(
            std::slice::from_ref(entry),
            column - 20.,
            results::SESSION_INLINE_TILE_HEIGHT,
        );
        crate::session_results::tile(
            entry,
            height,
            id,
            results::session_result_tile_caption(entry).to_string(),
            &self.images,
            None,
            cx,
        )
    }
}
