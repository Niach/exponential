//! Rendering tool rows: scripts, comments, edits, groups, check-ins, subagents.

use super::*;

impl SteerSessionView {
    /// One tool call's row plus whatever hangs off it — EXP-1324: a Trace
    /// line ("Ran ./gradlew …"). A SETTLED call that printed is collapsible
    /// onto its Output CodeBlock (`execute` = `ansi`, a failed call the
    /// destructive variant); a settled `execute` whose output parses as a
    /// test run with failures adds the failed-tests line under it.
    ///
    /// EXP-1206: the row still RUNNING is its headline alone (it shimmers);
    /// every settled row folds the WIRE's own tail-cut output, on the runner
    /// exactly as on a viewer (EXP-895 runner parity).
    pub(super) fn render_tool_item(
        &self,
        item: &FeedItem,
        mode: ToolRowMode,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let FeedKind::Tool {
            name,
            detail,
            failed,
            output,
            settled,
            preview,
            diff,
            tool_kind,
            ..
        } = &item.kind
        else {
            return div().into_any_element();
        };
        // EXP-1279: a code-mode script is its Script card.
        if steer::script_card::is_script_tool(name) {
            return self.render_script_card(item, cx);
        }
        // EXP-1241: a settled comment call shows the comment it posted.
        if let Some(card) = self.render_comment_call(item, cx) {
            return card;
        }
        let id = item.id;
        let kind = tool_kind.map(|kind| kind.as_str()).unwrap_or("other");
        // The live tail never streams output (EXP-1206).
        let printed = (mode != ToolRowMode::Live)
            .then_some(output.as_deref())
            .flatten()
            .filter(|text| !text.trim().is_empty());
        let weak = cx.entity().downgrade();
        let toggle = |set: fn(&mut Self) -> &mut HashSet<FeedItemId>| {
            let entity = weak.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = entity.update(cx, |this, cx| {
                    let set = set(this);
                    if !set.insert(id) {
                        set.remove(&id);
                    }
                    cx.notify();
                });
            }
        };
        let output_block = |printed: &str, destructive: bool, key: &str, cx: &App| {
            crate::code_block::code_block(
                crate::code_block::CodeBlockProps {
                    id: SharedString::from(format!("steer-tool-{key}-{id}")),
                    title: Some(SharedString::from(steer::trace::copy::OUTPUT)),
                    code: printed.to_string(),
                    language: if kind == "execute" { "ansi" } else { "plain" },
                    destructive,
                    copyable: true,
                    follow: false,
                },
                cx,
            )
        };
        // EXP-846: one of OUR MCP calls reads as product work (the mark, the
        // contract's caption, the answer's preview); everything else is the
        // Trace tool line.
        let row = match steer::exp_tool_display(name, *settled) {
            Some(display) => {
                // EXP-1172: a settled `sessions_show` call's picture, once it
                // is in the run's synced results (an upload in flight = none).
                let picture = self.inline_picture_for(item, cx);
                exp_tool_call_row(
                    item.id,
                    display,
                    detail.as_deref(),
                    *failed,
                    *settled,
                    preview.as_ref(),
                    picture,
                    window,
                    cx,
                )
            }
            None => {
                let model = steer::trace::trace_tool(kind, name, detail.as_deref(), *settled, *failed);
                // #EDE-129: find in chat's marks on the title, its output's hint.
                let mut line = TraceLine::from_model(("steer-tool", id as usize), &model).marks(self.find_title_marks(item, &model.title));
                if let Some(hint) = self.find_output_hint(item) {
                    line = line.description(Some(hint));
                }
                match printed {
                    Some(printed) => {
                        let open = self.expanded_extras.contains(&id);
                        let content = open.then(|| output_block(printed, *failed, "output", cx));
                        div()
                            .id(("session-tool-output", id as usize))
                            .w_full()
                            .child(trace_collapsible(
                                line,
                                open,
                                toggle(|this| &mut this.expanded_extras),
                                content,
                                window,
                                cx,
                            ))
                            .into_any_element()
                    }
                    None => trace_line(line, window, cx),
                }
            }
        };
        // EXP-1324: a settled test run with failures IS its failed-tests
        // line (trace.json), opening onto the same output — it replaces the
        // call's own "Ran …" line, as on web, iOS and Android.
        let tests = (kind == "execute" && *settled)
            .then_some(printed)
            .flatten()
            .and_then(|printed| {
                // Parsed once at settle ([`Self::refresh_test_results`]).
                let results = self.test_results.get(&id).and_then(|(_, results)| results.as_ref());
                let model = steer::trace::trace_failed_tests(results)?;
                let open = self.expanded_cards.contains(&id);
                let content = open.then(|| output_block(printed, true, "tests", cx));
                Some(trace_collapsible(
                    TraceLine::from_model(("steer-tool-tests", id as usize), &model),
                    open,
                    toggle(|this| &mut this.expanded_cards),
                    content,
                    window,
                    cx,
                ))
            });
        let row = tests.unwrap_or(row);
        if mode == ToolRowMode::Nested {
            return row;
        }
        // EXP-916: a patch never hangs off a tool row — it belongs to the
        // edited-files card its run grouped into. An edit the engine tagged
        // with a workflow id whose frame never arrived is grouped into
        // NOTHING, though, so it gets a card of its own rather than losing
        // its patch.
        let card = diff
            .as_deref()
            .filter(|diff| !diff.is_empty())
            .map(|_| self.render_edits_card(id, &[item], cx));
        if card.is_none() {
            return row;
        }
        trace_stack(
            std::iter::once(row).chain(card).collect(),
            TraceSize::Sm,
        )
        .into_any_element()
    }

    /// EXP-1279 — the Script card of a `codemode__exec` call. The call log
    /// and the script source ride the settled tool item once the engine
    /// publishes them ([`script_card_input`]); until then the card is its
    /// title, the spinner while it runs.
    pub(super) fn render_script_card(&self, item: &FeedItem, cx: &mut gpui::Context<Self>) -> AnyElement {
        let (input, failed, source) = script_card_input(item);
        let card = steer::script_card::script_card(&input);
        let id = item.id;
        // #EXP-2297: the patch's files, only when a row shows one.
        let files = if card.groups.iter().any(|group| !group.files.is_empty()) {
            steer::script_card::script_diff_files(input.diff.as_deref())
        } else {
            Vec::new()
        };
        crate::script_card::script_card(
            crate::script_card::ScriptCardProps {
                id: SharedString::from(format!("steer-script-{id}")),
                card: &card,
                running: input.running,
                failed,
                source,
                source_open: self.expanded_cards.contains(&id),
                on_toggle_source: Some({
                    let entity = cx.entity().downgrade();
                    std::rc::Rc::new(move |_window: &mut Window, cx: &mut App| {
                        let _ = entity.update(cx, |this, cx| {
                            if !this.expanded_cards.insert(id) {
                                this.expanded_cards.remove(&id);
                            }
                            cx.notify();
                        });
                    })
                }),
                item_id: id,
                files,
                open_paths: self.expanded_edit_rows.get(&id),
                on_toggle_file: Some(std::rc::Rc::new(cx.listener(move |this, path: &str, _window, cx| {
                    let rows = this.expanded_edit_rows.entry(id).or_default();
                    if !rows.insert(path.to_string()) {
                        rows.remove(path);
                    }
                    cx.notify();
                }))),
            },
            cx,
        )
    }

    /// EXP-1241 — a SETTLED `exponential_comments_create` call renders the
    /// real comment: "Commented on <issue chip>" over the comment in the
    /// timeline's style (the agent's mark, the author, `via MCP`, the time;
    /// the body clamped to three lines). The comment id is the answer's
    /// `comment@` ref; the body is the synced row's (else the ref's excerpt).
    /// A click opens the issue scrolled to the comment. `None` for any other
    /// call — and for a comment call still running or failed, which keeps
    /// its ordinary row.
    pub(super) fn render_comment_call(&self, item: &FeedItem, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let FeedKind::Tool { name, settled, failed, preview, settled_at, .. } = &item.kind else {
            return None;
        };
        if !*settled || *failed || steer::exp_tool_row(name) != Some(COMMENTS_CREATE_ROW) {
            return None;
        }
        let preview = preview.as_ref()?;
        let comment_ref = preview.refs.iter().find(|r| r.kind == "comment")?;
        let issue_ref = preview.refs.iter().find(|r| r.kind == "issue");
        let muted = cx.theme().muted_foreground;
        let collections = sync::Store::try_global(cx).map(|store| store.collections().clone());
        let comment = collections
            .as_ref()
            .and_then(|collections| collections.comments.read(cx).get(&comment_ref.id).cloned());
        let author = match comment.as_ref() {
            Some(comment) => {
                let user = comment
                    .author_id
                    .as_deref()
                    .and_then(|author_id| collections.as_ref()?.users.read(cx).get(author_id).cloned());
                // #EXP-1383: an agent's session wrote it → the agent's name.
                let agent = comment
                    .author_agent_id
                    .as_deref()
                    .and_then(|agent_id| crate::queries::agent_actor(cx, agent_id))
                    .map(|agent| agent.name);
                Some(agent.unwrap_or_else(|| crate::comments::chat_comment_author(comment, user.as_ref())))
            }
            // Not synced here yet: the run's owner, whose key posted it.
            None => self.row.as_ref().and_then(|row| {
                let owner = row.user_id.as_deref()?;
                let user = collections.as_ref()?.users.read(cx).get(owner).cloned()?;
                user.name.clone().filter(|name| !name.trim().is_empty())
            }),
        };
        let now = chrono::Utc::now().timestamp();
        let meta = match comment.as_ref() {
            Some(comment) => crate::comments::chat_comment_meta(
                comment,
                crate::comments::via_app_name(comment, cx).as_deref(),
                now,
            ),
            // The settle's own time until the row syncs (the synced meta's
            // "<time> · via MCP" order). #EXP-1383: an agent's own comment
            // never reads via MCP.
            None => {
                let agent_tree = self
                    .row
                    .as_ref()
                    .is_some_and(|row| row.agent_id.is_some() || row.started_by_agent_id.is_some());
                let ago = settled_at.map(|ms| crate::comments::relative_time_epoch(ms.div_euclid(1000), now));
                match (ago, agent_tree) {
                    (Some(ago), false) => format!("{ago} · via MCP"),
                    (Some(ago), true) => ago,
                    (None, false) => "via MCP".to_string(),
                    (None, true) => String::new(),
                }
            }
        };
        let body = comment
            .as_ref()
            .and_then(|comment| comment.body.clone())
            .or_else(|| comment_ref.title.clone())
            .unwrap_or_default();
        // The synced row's issue, else the answer's own issue ref.
        let issue_id = comment
            .as_ref()
            .map(|comment| comment.issue_id.clone())
            .or_else(|| issue_ref.map(|issue_ref| issue_ref.id.clone()).filter(|id| !id.is_empty()));
        let id = item.id;
        let mark = match self.builtin_agent() {
            Some(agent) => crate::coding_selects::agent_mark(agent).xsmall().into_any_element(),
            None => Icon::from(crate::icons::ExpIcon::Logo).xsmall().text_color(muted).into_any_element(),
        };
        let entity = cx.entity().downgrade();
        let on_toggle: std::rc::Rc<dyn Fn(&mut Window, &mut App)> = std::rc::Rc::new(move |_window, cx| {
            let _ = entity.update(cx, |this, cx| {
                if !this.expanded_bodies.insert(id) {
                    this.expanded_bodies.remove(&id);
                }
                cx.notify();
            });
        });
        let on_open = issue_id.map(|issue_id| {
            let comment_id = comment_ref.id.clone();
            std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
                crate::comments::open_issue_at_comment(&issue_id, &comment_id, window, cx)
            }) as std::rc::Rc<dyn Fn(&mut Window, &mut App)>
        });
        let header = tool_text(h_flex())
            .w_full()
            .min_w_0()
            .gap_2()
            .items_center()
            .child(Icon::from(crate::icons::ExpIcon::Logo).xsmall().text_color(muted))
            .child(div().flex_shrink_0().child(SharedString::from(COMMENTED_ON_LABEL)))
            .children(
                issue_ref.map(|issue_ref| exp_entity_chip_row(id, std::slice::from_ref(issue_ref), cx)),
            );
        let card = crate::comments::chat_comment_card(
            crate::comments::ChatCommentProps {
                id: SharedString::from(format!("steer-comment-{id}")),
                mark,
                author,
                meta,
                body,
                team_id: self.ref_team_id(cx),
                bare_refs: false,
                expanded: self.expanded_bodies.contains(&id),
                on_toggle: Some(on_toggle),
                on_open,
                images: Some(self.images.clone()),
            },
            cx,
        );
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .p_3()
                .rounded(px(theme::tokens::radius::LG))
                .border_1()
                .border_color(theme::tokens::glass::STROKE_CARD.to_hsla())
                .bg(crate::dock::card_fill())
                .child(header)
                .child(card)
                .into_any_element(),
        )
    }

    /// EXP-916 — THE edited-files card for a [`steer::feed::FeedRow::Edits`].
    ///
    /// The members' patches are the wire's own (`tool_update`), falling back
    /// while a call is still RUNNING to what the local engine has written so
    /// far ([`crate::session_extras::LocalExtras::edit_patch`]) — so the
    /// runner sees a live edit's diff instead of a `pending` row, and a
    /// remote viewer sees exactly what the publisher sent. The view itself is
    /// the contract's ([`domain::edit_card::edit_card`]), memoised per card
    /// (EXP-884: a long run must not re-parse every patch every frame).
    pub(super) fn render_edits_card(
        &self,
        id: FeedItemId,
        items: &[&FeedItem],
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let members: Vec<domain::edit_card::EditCardMember<'_>> = items
            .iter()
            .map(|item| {
                let (detail, diff, settled, failed) = match &item.kind {
                    FeedKind::Tool { detail, diff, settled, failed, .. } => {
                        (detail.as_deref(), diff.as_deref(), *settled, *failed)
                    }
                    _ => (None, None, true, false),
                };
                domain::edit_card::EditCardMember {
                    id: item.id,
                    detail,
                    diff: diff.or_else(|| self.extras.edit_patch(item.id)),
                    settled,
                    failed,
                }
            })
            .collect();
        // The ONE live row ×4: the transcript's running tool row, and only
        // when it is this card's last member.
        let live = steer::feed::live_tool_row_id(self.feed.items())
            .filter(|_| self.phase == ViewerPhase::Live);
        let view = self.edit_memo.card(id, &members, live);
        // The reader's OWN set, or none yet — then the card follows the live
        // row, and the first click copies THAT (so the live row folds too).
        let open = self.expanded_edit_rows.get(&id);
        let live_path = view
            .live_index
            .and_then(|at| view.rows.get(at))
            .map(|row| row.path.clone());
        crate::session_extras::render_edit_card(
            id,
            &view,
            open,
            self.expanded_cards.contains(&id),
            std::rc::Rc::new(cx.listener(move |this, path: &str, _window, cx| {
                let rows = this
                    .expanded_edit_rows
                    .entry(id)
                    .or_insert_with(|| live_path.iter().cloned().collect());
                if !rows.insert(path.to_string()) {
                    rows.remove(path);
                }
                cx.notify();
            })),
            Box::new(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                if !this.expanded_cards.insert(id) {
                    this.expanded_cards.remove(&id);
                }
                cx.notify();
            })),
            cx,
        )
    }

    pub(super) fn render_body_folding(
        &self,
        id: FeedItemId,
        text: &str,
        fold: bool,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        // EXP-698: every body this renders is a CHAT body — the user bubble,
        // the plan card, the ask card, a stepper step — so the rhythm and the
        // code tint are set once, here.
        let view = self.with_issue_chips(
            crate::markdown::MarkdownView::new(
                SharedString::from(format!("steer-body-{id}")),
                text.to_string(),
            )
            .chat(true)
            .autolink(true)
            .selectable(true)
            .images(self.images.clone()),
            cx,
        );
        self.fold_element(id, view.into_any_element(), fold && card_clampable(text), cx)
    }

    /// A card body folded to its first [`CARD_FOLD_LINES`] lines behind
    /// THE "Show more" / "Show less" text button when `folds`.
    pub(super) fn fold_element(&self, id: FeedItemId, view: AnyElement, folds: bool, cx: &mut gpui::Context<Self>) -> AnyElement {
        if !folds {
            return div().w_full().min_w_0().child(view).into_any_element();
        }
        let expanded = self.expanded_bodies.contains(&id);
        v_flex()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .when(!expanded, |this| this.max_h(fold_height()).overflow_hidden())
                    .child(view),
            )
            .child(
                // EXP-963: the shared in-place text toggle, not a muted line
                // of this view's own.
                text_button(
                    ("steer-body-toggle", id as usize),
                    if expanded { "Show less" } else { "Show more" },
                    TextButtonVariant::Text,
                    cx,
                )
                .mt_1()
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    if !this.expanded_bodies.insert(id) {
                        this.expanded_bodies.remove(&id);
                    }
                    cx.notify();
                })),
            )
            .into_any_element()
    }

    pub(super) fn render_tool_run(
        &self,
        id: FeedItemId,
        items: &[&FeedItem],
        live_tail: bool,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        // EXP-1324: the group is a TraceCollapsible captioned by the ONE
        // summary every client derives ("Ran 3 commands · edited 2 files ·
        // 1 failed", EXP-785), its calls the Trace lines inside.
        let line = TraceLine::new(
            ("steer-tool-run", id as usize),
            Icon::new(registry::TRACE_TOOL),
            tool_group_caption(items),
        );
        self.render_group(id, line, items, live_tail, false, window, cx)
    }

    /// EXP-1324 — a tool group as ONE Trace collapsible: closed it is the
    /// caption alone (a run still going keeps its newest call visible under
    /// it, EXP-895 — the live tail never streams output); open, every call's
    /// line sits on the rail. `pictures` = a folded Exponential run still
    /// shows its calls' inline tiles (EXP-1172).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_group(
        &self,
        id: FeedItemId,
        line: TraceLine,
        items: &[&FeedItem],
        live_tail: bool,
        pictures: bool,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let expanded = self.expanded_groups.contains(&id);
        let content = expanded.then(|| {
            trace_stack(
                items
                    .iter()
                    .filter(|item| item.is_tool())
                    .map(|item| self.render_tool_item(item, self.tool_row_mode(item), window, cx))
                    .collect(),
                TraceSize::Sm,
            )
            .into_any_element()
        });
        let entity = cx.entity().downgrade();
        let header = trace_collapsible(
            line,
            expanded,
            move |_, cx| {
                let _ = entity.update(cx, |this, cx| {
                    if !this.expanded_groups.insert(id) {
                        this.expanded_groups.remove(&id);
                    }
                    cx.notify();
                });
            },
            content,
            window,
            cx,
        );
        if expanded {
            return header;
        }
        let tail = live_tail
            .then(|| items.last().filter(|item| item.is_tool()).copied())
            .flatten();
        let mut folded: Vec<AnyElement> = Vec::new();
        if pictures {
            // EXP-1172: a picture never hides in a fold — a FOLDED run of
            // `sessions_show` calls draws its calls' inline tiles in call
            // order under the caption. The live tail's own row draws its.
            for item in items {
                if tail.is_some_and(|tail| tail.id == item.id) {
                    continue;
                }
                if let Some(tile) = self.inline_picture_for(item, cx) {
                    folded.push(tile);
                }
            }
        }
        if let Some(item) = tail {
            folded.push(self.render_tool_item(item, ToolRowMode::Live, window, cx));
        }
        if folded.is_empty() {
            return header;
        }
        v_flex()
            .w_full()
            .min_w_0()
            .child(header)
            .child(trace_content(
                trace_stack(folded, TraceSize::Sm).into_any_element(),
                TraceSize::Sm,
                cx,
            ))
            .into_any_element()
    }

    /// #FEED-317 (transcript-grouping.json `checkInCases`): THE schedule line
    /// = the tool-group row ([`Self::render_group`]'s Trace collapsible):
    /// `Schedule ×5 · 11:15–12:15`, opening to one line per tick; one tick
    /// never opens.
    pub(super) fn render_check_in(
        &self,
        id: FeedItemId,
        ticks: &[Option<i64>],
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        use domain::transcript_grouping::check_in_label;
        let clock = |at: Option<i64>| at.map(crate::session_chat::clock_ms);
        let first = clock(ticks.first().copied().flatten());
        let last = clock(ticks.last().copied().flatten());
        let line = TraceLine::new(
            ("steer-check-in", id as usize),
            Icon::new(registry::TRIGGER_SCHEDULE),
            check_in_label(ticks.len() as u32, first.as_deref(), last.as_deref()),
        );
        if ticks.len() < 2 {
            return trace_line(line, window, cx);
        }
        let expanded = self.expanded_groups.contains(&id);
        let content = expanded.then(|| {
            trace_stack(
                ticks
                    .iter()
                    .enumerate()
                    .map(|(index, at)| {
                        let at = clock(*at);
                        trace_line(
                            TraceLine::new(
                                gpui::ElementId::NamedInteger(format!("steer-check-in-{id}").into(), index as u64),
                                Icon::new(registry::TRIGGER_SCHEDULE),
                                check_in_label(1, at.as_deref(), at.as_deref()),
                            ),
                            window,
                            cx,
                        )
                    })
                    .collect(),
                TraceSize::Sm,
            )
            .into_any_element()
        });
        let entity = cx.entity().downgrade();
        trace_collapsible(
            line,
            expanded,
            move |_, cx| {
                let _ = entity.update(cx, |this, cx| {
                    if !this.expanded_groups.insert(id) {
                        this.expanded_groups.remove(&id);
                    }
                    cx.notify();
                });
            },
            content,
            window,
            cx,
        )
    }

    /// EXP-948 — a run of ≥2 consecutive calls to the SAME Exponential MCP
    /// tool. Our own work never hides inside a generic "N other tools" fold:
    /// the run wears the brand mark every single call of ours carries and the
    /// contract's own plural caption, and it opens to the individual rows
    /// ("Read issue EXP-901") like any tool group.
    pub(super) fn render_exp_tool_run(
        &self,
        id: FeedItemId,
        items: &[&FeedItem],
        live_tail: bool,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        // The app's own mark, exactly as a single call of ours draws it, and
        // the contract's own plural caption.
        let line = TraceLine::new(
            ("steer-exp-tool-run", id as usize),
            Icon::from(crate::icons::ExpIcon::Logo),
            exp_tool_group_caption(items),
        );
        self.render_group(id, line, items, live_tail, true, window, cx)
    }

    /// EXP-1324 — a subagent is its Trace line: "Running the Explore agent"
    /// (shimmering) → "Ran the Explore agent" with its duration as the
    /// outline Badge. A click opens its tab (its own transcript), as the
    /// Work card did (EXP-1240).
    pub(super) fn render_subagent(
        &self,
        id: FeedItemId,
        items: &[&FeedItem],
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let summary = summarize_subagent_row(items);
        let running = matches!(
            items.iter().find_map(|item| match &item.kind {
                FeedKind::Subagent { status, .. } => Some(*status),
                _ => None,
            }),
            Some(SubagentStatus::Started)
        ) && !summary.done;
        // EXP-1259 #11: elapsed from the `started` marker to the settling
        // one (to now while it runs).
        let marker_at = |wanted: SubagentStatus| {
            items.iter().find_map(|item| match &item.kind {
                FeedKind::Subagent { status, at, .. } if *status == wanted => *at,
                _ => None,
            })
        };
        let elapsed_ms = work_elapsed_ms(
            marker_at(SubagentStatus::Started),
            marker_at(SubagentStatus::Completed),
            running,
            now_epoch_ms(),
        );
        let label = if summary.agent_type.trim().is_empty() {
            summary.title.clone().unwrap_or_default()
        } else {
            summary.agent_type.clone()
        };
        let model = steer::trace::trace_subagent(
            &label,
            running,
            false,
            elapsed_ms.map(|ms| ms as i64),
        );
        let line = TraceLine::from_model(("steer-subagent", id as usize), &model).badge(true);
        let element = match items.iter().find_map(|item| item.subagent_id().map(str::to_string)) {
            Some(subagent_id) => trace_link(
                line.chevron(true),
                cx.listener(move |this, _: &ClickEvent, window, cx| this.open_lane(subagent_id.clone(), window, cx)),
                window,
                cx,
            ),
            None => trace_line(line, window, cx),
        };
        // EXP-856 §4: a duplicate edge on an ORDINARY subagent stays under
        // its line.
        let warnings: Vec<AnyElement> = crate::session_rows::duplicate_warnings(
            &items.iter().map(|item| (*item).clone()).collect::<Vec<_>>(),
        )
        .iter()
        .map(|warning| self.render_duplicate_row(warning, cx))
        .collect();
        if warnings.is_empty() {
            return element;
        }
        trace_stack(std::iter::once(element).chain(warnings).collect(), TraceSize::Sm)
            .into_any_element()
    }
}
