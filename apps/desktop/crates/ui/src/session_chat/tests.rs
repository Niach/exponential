use super::*;

/// plan-page.json #FEED-191: a tab decision lands only when it succeeds; a
/// decision from the Conversation never enters.
#[gpui::test]
fn a_decision_on_the_plan_tab_lands_only_on_success(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        cx.default_global::<PlanTabDecisions>().asked.insert("m1".into(), "r1".into());
        cx.default_global::<PlanTabDecisions>().asked.insert("m2".into(), "r2".into());
        settle_plan_tab_decision("m1", true, cx);
        settle_plan_tab_decision("m2", false, cx);
        settle_plan_tab_decision("m3", true, cx);
        let decisions = cx.global::<PlanTabDecisions>();
        assert!(decisions.landed.contains("r1"));
        assert!(!decisions.landed.contains("r2"));
        assert_eq!(decisions.landed.len(), 1);
        assert!(decisions.asked.is_empty());
    });
}

/// #EXP-1732 (session-screen.json), an agent's chat the whole path: THE
/// tabs and the gear in its header, the chat full width on Chat; a way in
/// opens the plan as its own page (#EXP-2295), across frames and a
/// decision; its `‹` closes it; nothing ever opens beside the chat.
#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds reads gpui debug selectors (debug_assertions only)")]
fn an_agent_chats_plan_opens_as_its_own_page(cx: &mut gpui::TestAppContext) {
    use sync::ShapeRow as _;
    fn seed_plan(decision: Option<&str>, cx: &mut App) {
        let message: MessageRow = serde_json::from_value(serde_json::json!({
            "id": "m1",
            "conversation_id": "c1",
            "session_id": "r1",
            "author_kind": "agent",
            "body": "",
            "card": { "kind": "plan", "pages": [{"text": "# Ship it"}], "decision": decision },
            "created_at": "2026-11-04T10:00:00.000Z",
        }))
        .unwrap();
        let collections = Store::global(cx).collections().clone();
        collections.messages.update(cx, |collection, cx| {
            collection.seed(message.key(), message);
            cx.notify();
        });
    }
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
        let store = Store::open(cx, None, None);
        cx.set_global(store);
        // The relay view asks for it once the session row exists (#EXP-1412).
        crate::queries::set_own_device_id_for_test("d1", cx);
        let collections = Store::global(cx).collections().clone();
        let root: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "r1",
            "team_id": "t1",
            "root_id": "r1",
            "agent_id": "ag1",
            "status": "idle",
            "shared": true,
            "created_at": "2026-11-04T09:00:00.000Z",
            "updated_at": "2026-11-04T09:00:00.000Z",
        }))
        .unwrap();
        collections.sessions.update(cx, |collection, cx| {
            collection.seed(root.key(), root);
            cx.notify();
        });
        let conversation: domain::rows::ConversationRow = serde_json::from_value(serde_json::json!({
            "id": "c1",
            "session_id": "r1",
            "created_at": "2026-11-04T09:00:00.000Z",
        }))
        .unwrap();
        collections.conversations.update(cx, |collection, cx| {
            collection.seed(conversation.key(), conversation);
            cx.notify();
        });
        seed_plan(None, cx);
    });
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let beside: &'static str = SESSION_SCREEN.test_ids.beside.as_str();
    let draw = |cx: &mut gpui::VisualTestContext| {
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
    };
    draw(cx);
    // The chat full width; #FEED-271: an agent's chat has no tabs at
    // all (no Tabs), no plan tab.
    view.read_with(cx, |view, _| assert_eq!((view.tab, view.opened.clone()), (SessionScreenTab::Chat, None)));
    assert!(cx.debug_bounds(SESSION_SCREEN.test_ids.tabs.as_str()).is_none(), "no Tabs for an agent");
    assert!(cx.debug_bounds(beside).is_none(), "Chat alone = the chat full width");
    assert!(cx.debug_bounds(domain::plan_page::PLAN_PAGE.test_ids.tab.as_str()).is_none(), "no plan tab");

    // A way in opens the plan beside the chat, and it stays.
    cx.update(|_, cx| request_chat_plan("r1", "m1", cx));
    cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    draw(cx);
    view.read_with(cx, |view, _| assert_eq!(view.opened, Some(ChatOpened::Plan("m1".into()))));
    // #EXP-2295: its own pushed page, nothing beside the chat.
    assert!(cx.debug_bounds("session-item-header").is_some());
    assert!(cx.debug_bounds(beside).is_none());

    // Answering keeps it open.
    cx.update(|_, cx| seed_plan(Some("approved"), cx));
    draw(cx);
    view.read_with(cx, |view, _| assert_eq!(view.opened, Some(ChatOpened::Plan("m1".into()))));

    // Its back closes it: the chat full width again.
    cx.update(|window, cx| view.update(cx, |view, cx| view.close_item(window, cx)));
    draw(cx);
    view.read_with(cx, |view, _| assert_eq!(view.opened, None));
    assert!(cx.debug_bounds("session-item-header").is_none());

    // An agent has no Results tab: asked for, it never opens beside
    // the chat (the chat stays full width).
    cx.update(|window, cx| view.update(cx, |view, cx| view.set_tab(SessionScreenTab::Results, window, cx)));
    draw(cx);
    assert!(cx.debug_bounds(beside).is_none());
}

/// One agent chat ("r1") holding one agent message `body`.
fn seed_agent_chat(body: &'static str, cx: &mut gpui::TestAppContext) {
    use sync::ShapeRow as _;
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
        let store = Store::open(cx, None, None);
        cx.set_global(store);
        crate::queries::set_own_device_id_for_test("d1", cx);
        let collections = Store::global(cx).collections().clone();
        let root: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "r1",
            "team_id": "t1",
            "root_id": "r1",
            "agent_id": "ag1",
            "status": "idle",
            "shared": true,
            "created_at": "2026-11-04T09:00:00.000Z",
            "updated_at": "2026-11-04T09:00:00.000Z",
        }))
        .unwrap();
        collections.sessions.update(cx, |collection, cx| {
            collection.seed(root.key(), root);
            cx.notify();
        });
        let conversation: domain::rows::ConversationRow = serde_json::from_value(serde_json::json!({
            "id": "c1",
            "session_id": "r1",
            "created_at": "2026-11-04T09:00:00.000Z",
        }))
        .unwrap();
        collections.conversations.update(cx, |collection, cx| {
            collection.seed(conversation.key(), conversation);
            cx.notify();
        });
        let message: MessageRow = serde_json::from_value(serde_json::json!({
            "id": "m1",
            "conversation_id": "c1",
            "session_id": "r1",
            "author_kind": "agent",
            "body": body,
            "created_at": "2026-11-04T10:00:00.000Z",
        }))
        .unwrap();
        collections.messages.update(cx, |collection, cx| {
            collection.seed(message.key(), message);
            cx.notify();
        });
    });
}

/// #EXP-1732: the agent's reply as the root's session view streams it
/// (the Chat tab IS that view).
fn stream_reply(view: &Entity<SessionChatScreenView>, body: &'static str, cx: &mut gpui::VisualTestContext) {
    cx.update(|_, cx| {
        let inner = view.read(cx).root_view.read(cx).inner().clone();
        inner.update(cx, |inner, cx| {
            inner.apply_events_for_test(
                vec![
                    steer::ViewerEvent::Phase(steer::ViewerPhase::Live),
                    steer::ViewerEvent::Activity(1, steer::ActivityEvent::narration(body)),
                ],
                cx,
            )
        });
    });
}

/// #EDE-65 lane O: the Chat tab's transcript document (the root's
/// session view's).
fn chat_document(view: &Entity<SessionChatScreenView>, cx: &mut gpui::VisualTestContext) -> Entity<eui_gpui::view::SurfaceView> {
    cx.update(|_, cx| {
        let inner = view.read(cx).root_view.read(cx).inner().clone();
        let document = inner.read(cx).chat_document().cloned();
        document.expect("the Chat tab mounts its transcript document")
    })
}

/// The document's painted Markdowns `(y, text, id)`, top to bottom (a
/// bubble's text is its MessageBubble's Markdown part).
fn painted_markdowns(document: &Entity<eui_gpui::view::SurfaceView>, cx: &mut gpui::VisualTestContext) -> Vec<(f32, String, String)> {
    cx.update(|_, cx| {
        let document = document.read(cx);
        let mut texts: Vec<(f32, String, String)> = document
            .placed_nodes()
            .iter()
            .filter(|node| node.component == "Markdown" && !node.hidden && !node.removed)
            .filter_map(|node| {
                let bounds = document.painted_bounds(&node.id)?;
                Some((f32::from(bounds.origin.y), node.props.get("text")?.as_str()?.to_string(), node.id.clone()))
            })
            .collect();
        texts.sort_by(|a, b| a.0.total_cmp(&b.0));
        texts
    })
}

/// The painted bounds of the bubble text `text` in the Chat tab.
fn bubble_text_bounds(view: &Entity<SessionChatScreenView>, text: &str, cx: &mut gpui::VisualTestContext) -> gpui::Bounds<gpui::Pixels> {
    let document = chat_document(view, cx);
    let id = painted_markdowns(&document, cx).into_iter().find(|(_, painted, _)| painted == text).map(|(_, _, id)| id).expect("the bubble's text paints");
    cx.update(|_, cx| document.read(cx).painted_bounds(&id)).expect("painted")
}

/// #EDE-65 lane O: the Chat tab's transcript IS the shared chat
/// document: a person's prompt and the agent's narration are its
/// bubbles, a tool row is the view's own row painted by the host (a
/// host row, measured at its own height), in the feed's order.
#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds reads gpui debug selectors (debug_assertions only)")]
fn the_chat_tab_draws_its_transcript_as_the_chat_document(cx: &mut gpui::TestAppContext) {
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    cx.update(|_, cx| {
        let inner = view.read(cx).root_view.read(cx).inner().clone();
        inner.update(cx, |inner, cx| {
            inner.apply_events_for_test(
                vec![
                    steer::ViewerEvent::Phase(steer::ViewerPhase::Live),
                    steer::ViewerEvent::Activity(1, steer::ActivityEvent::user_message("Ship the fix")),
                    steer::ViewerEvent::Activity(2, steer::ActivityEvent::tool("Bash", Some("cargo test".into()))),
                    steer::ViewerEvent::Activity(3, steer::ActivityEvent::narration("All green.")),
                ],
                cx,
            )
        });
    });
    for _ in 0..4 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    let document = chat_document(&view, cx);
    let markdowns = painted_markdowns(&document, cx);
    let y_of = |text: &str| markdowns.iter().find(|(_, painted, _)| painted == text).map(|(y, _, _)| *y);
    // #FEED-239: the viewer's own prompt is the IDE's row (its avatar on
    // the right), a host row; the agent's narration the document's bubble.
    assert!(y_of("Ship the fix").is_none(), "the own prompt is a host row: {markdowns:?}");
    let reply = y_of("All green.").expect("the narration is the document's bubble");
    let painted = cx.update(|_, cx| view.read(cx).root_view.read(cx).inner().read(cx).chat_transcript().painted());
    let mut hosts: Vec<(String, gpui::Bounds<gpui::Pixels>)> = painted
        .iter()
        .filter(|id| id.starts_with("chat_row_host.r"))
        .filter_map(|id| {
            let bounds = cx.update(|_, cx| document.read(cx).painted_bounds(id))?;
            (f32::from(bounds.origin.y) < reply).then(|| (id.clone(), bounds))
        })
        .collect();
    hosts.sort_by(|a, b| f32::from(a.1.origin.y).total_cmp(&f32::from(b.1.origin.y)));
    assert!(hosts.len() >= 2, "the prompt and the tool row are host rows above the reply: {hosts:?}");
    // The tool row: the host row after the prompt's, before the reply.
    let tool = hosts.get(1).cloned();
    let (id, bounds) = tool.expect("the tool row is painted by the host between the bubbles");
    assert!(f32::from(bounds.size.height) > 0., "the host row has its height");
    let measured = cx.update(|_, cx| view.read(cx).root_view.read(cx).inner().read(cx).chat_transcript().host_height(&id));
    assert!(measured.is_some_and(|height| height > 0.), "the host measured its row: {measured:?}");
    // The row's own content PAINTED inside the frame the document gave it
    // (a host row whose element failed or was clipped away left its
    // space blank).
    let key = id.strip_prefix("chat_row_host.").expect("a host id");
    let selector: &'static str = Box::leak(format!("chat-host-row.{key}").into_boxed_str());
    let content = cx.debug_bounds(selector).expect("the host row's content paints");
    assert!(f32::from(content.size.height) > 0., "{content:?}");
    assert!((f32::from(content.origin.y) - f32::from(bounds.origin.y)).abs() < 1., "it paints in its frame: {content:?} vs {bounds:?}");
    assert!(f32::from(content.size.height) <= f32::from(bounds.size.height) + 0.5, "inside its frame: {content:?} vs {bounds:?}");
}

/// #EDE-65 lane O (transcript-grouping.json `maxWidth.wide`): an `in`
/// bubble's cap is 62 % of the column RIGHT of the avatar column (32 +
/// 8 px), as the IDE's own bubble was, not of the whole row.
#[gpui::test]
fn an_in_bubbles_cap_is_of_the_column_right_of_the_avatar(cx: &mut gpui::TestAppContext) {
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let long = "A reply long enough to wrap: ".repeat(12);
    cx.update(|_, cx| {
        let inner = view.read(cx).root_view.read(cx).inner().clone();
        inner.update(cx, |inner, cx| {
            inner.apply_events_for_test(
                vec![steer::ViewerEvent::Phase(steer::ViewerPhase::Live), steer::ViewerEvent::Activity(1, steer::ActivityEvent::narration(&long))],
                cx,
            )
        });
    });
    for _ in 0..4 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    let document = chat_document(&view, cx);
    let (row, bubble) = cx.update(|_, cx| {
        let document = document.read(cx);
        let id = |prefix: &str| {
            document.placed_nodes().iter().find(|n| n.id.starts_with(prefix) && !n.hidden && !n.removed).map(|n| n.id.clone()).expect(prefix)
        };
        let row = document.painted_bounds(&id("chat_row_agent.")).expect("the row paints");
        let bubble = document.painted_bounds(&id("chat_agent_bubble_in.bubble.")).expect("the bubble paints");
        (row, bubble)
    });
    let sizes = transcript_sizes();
    let column = f32::from(row.size.width) - sizes.avatar - sizes.avatar_gap;
    let cap = column * sizes.max_width.wide;
    assert!((f32::from(bubble.size.width) - cap).abs() < 1., "bubble {} vs 62 % of {column} = {cap}", f32::from(bubble.size.width));
    assert!((f32::from(bubble.origin.x) - f32::from(row.origin.x) - sizes.avatar - sizes.avatar_gap).abs() < 1., "right of the avatar column");
}

/// #VAPP-258 (#EDE-65 lane O): the live reply (the run's last item, a
/// narration, while live) is the one bubble whose Markdown streams (its
/// unfinished tail held back), as `render_narration` did; once a row
/// follows it, or the run settles, it reads whole.
#[gpui::test]
fn the_live_reply_streams_in_the_chat_document(cx: &mut gpui::TestAppContext) {
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let apply = |events: Vec<steer::ViewerEvent>, cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            let inner = view.read(cx).root_view.read(cx).inner().clone();
            inner.update(cx, |inner, cx| inner.apply_events_for_test(events, cx));
        });
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
    };
    apply(
        vec![
            steer::ViewerEvent::Phase(steer::ViewerPhase::Live),
            steer::ViewerEvent::Activity(1, steer::ActivityEvent::narration("Earlier **bo")),
            steer::ViewerEvent::Activity(2, steer::ActivityEvent::tool("Bash", Some("ls".into()))),
            steer::ViewerEvent::Activity(3, steer::ActivityEvent::narration("Say **bo")),
        ],
        cx,
    );
    let document = chat_document(&view, cx);
    let streams = |text: &str, cx: &mut gpui::VisualTestContext| {
        assert!(painted_markdowns(&document, cx).iter().any(|(_, painted, _)| painted == text), "{text:?} paints");
        cx.update(|_, cx| document.read(cx).host_plugin().markdown_options_for(text, cx).streaming)
    };
    assert!(streams("Say **bo", cx), "the live reply streams");
    assert!(!streams("Earlier **bo", cx), "an earlier reply reads whole");
    apply(vec![steer::ViewerEvent::Activity(4, steer::ActivityEvent::tool("Bash", Some("pwd".into())))], cx);
    assert!(!streams("Say **bo", cx), "a row after it: it reads whole");
}

/// The root's session view under the Chat tab.
fn chat_inner(view: &Entity<SessionChatScreenView>, cx: &mut gpui::VisualTestContext) -> Entity<crate::steer_viewer::SteerSessionView> {
    cx.update(|_, cx| view.read(cx).root_view.read(cx).inner().clone())
}

fn apply_events(view: &Entity<SessionChatScreenView>, events: Vec<steer::ViewerEvent>, cx: &mut gpui::VisualTestContext) {
    let inner = chat_inner(view, cx);
    inner.update(cx, |inner, cx| inner.apply_events_for_test(events, cx));
}

/// ONE frame, nothing deferred run after it.
fn one_frame(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn settle_frames(cx: &mut gpui::VisualTestContext) {
    for _ in 0..4 {
        one_frame(cx);
        cx.run_until_parked();
    }
}

/// The document's transcript list `(offset, viewport, content)`.
fn chat_extent(view: &Entity<SessionChatScreenView>, cx: &mut gpui::VisualTestContext) -> (f32, f32, f32) {
    let document = chat_document(view, cx);
    cx.update(|_, cx| document.read(cx).scroll_extent(crate::chat_tab_transcript::SCROLL)).expect("the transcript laid out")
}

fn chat_at_bottom(view: &Entity<SessionChatScreenView>, cx: &mut gpui::VisualTestContext) -> bool {
    let (offset, viewport, content) = chat_extent(view, cx);
    (offset - (content - viewport).max(0.)).abs() < 0.5
}

fn chat_follows(view: &Entity<SessionChatScreenView>, cx: &mut gpui::VisualTestContext) -> bool {
    let inner = chat_inner(view, cx);
    cx.update(|_, cx| inner.read(cx).chat_transcript().following())
}

/// A wheel over the transcript (`dy` > 0 = up), dispatched without
/// drawing a frame.
#[allow(deprecated)]
fn wheel_chat(view: &Entity<SessionChatScreenView>, dy: f32, cx: &mut gpui::VisualTestContext) {
    let document = chat_document(view, cx);
    let list = cx.update(|_, cx| document.read(cx).painted_bounds(crate::chat_tab_transcript::SCROLL)).expect("the transcript painted");
    let position = list.center();
    let event = gpui::ScrollWheelEvent { position, delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(dy))), ..Default::default() };
    cx.update(|window, cx| {
        window.dispatch_event(gpui::InputEvent::to_platform_input(event), cx);
    });
}

/// Every host row the document laid out now: its painted id, the
/// height it was laid out at and the height the host measured.
fn host_rows_now(view: &Entity<SessionChatScreenView>, cx: &mut gpui::VisualTestContext) -> Vec<(String, f32, Option<f32>)> {
    let document = chat_document(view, cx);
    let inner = chat_inner(view, cx);
    cx.update(|_, cx| {
        let document = document.read(cx);
        let transcript = inner.read(cx).chat_transcript();
        document
            .placed_nodes()
            .iter()
            .filter(|node| node.component == "Embed" && !node.removed && !node.hidden && node.id.starts_with("chat_row_host.r"))
            .filter_map(|node| Some((node.id.clone(), document.frame(node.index)?.h, transcript.host_height(&node.id))))
            .collect()
    })
}

/// #EDE-65 lane O: a host row (a tool row) is measured where the
/// document is about to paint it: from the first frame it shows, and a
/// row arriving later on the frame it arrives, it is laid out at its
/// measured height (never at the estimate, then a jump).
#[gpui::test]
fn a_host_row_paints_at_its_measured_height_from_its_first_frame(cx: &mut gpui::TestAppContext) {
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let mut events = vec![steer::ViewerEvent::Phase(steer::ViewerPhase::Live)];
    for n in 0..6u64 {
        events.push(steer::ViewerEvent::Activity(2 * n + 1, steer::ActivityEvent::tool("Bash", Some(format!("cargo test -p crate{n}")))));
        events.push(steer::ViewerEvent::Activity(2 * n + 2, steer::ActivityEvent::narration("Checked.")));
    }
    apply_events(&view, events, cx);
    let mut seen = 0;
    for frame in 0..4 {
        one_frame(cx);
        for (id, laid_out, measured) in host_rows_now(&view, cx) {
            seen += 1;
            assert_eq!(Some(laid_out), measured, "frame {frame}: {id} laid out at its measured height");
            assert!(laid_out > 0.);
        }
        cx.run_until_parked();
    }
    assert!(seen > 0, "the tool rows laid out");
    // Every frame drawn so far (the updates draw some too): no row ever
    // painted in a frame other than its measured height.
    let inner = chat_inner(&view, cx);
    let misfits = cx.update(|_, cx| inner.read(cx).chat_transcript().misfits());
    assert!(misfits.is_empty(), "rows painted at an unmeasured height: {misfits:?}");
    apply_events(&view, vec![steer::ViewerEvent::Activity(20, steer::ActivityEvent::tool("Read", Some("src/lib.rs".into())))], cx);
    one_frame(cx);
    let rows = host_rows_now(&view, cx);
    assert!(rows.len() > 6, "the new row laid out: {rows:?}");
    for (id, laid_out, measured) in rows {
        assert_eq!(Some(laid_out), measured, "{id} on the frame it arrived");
    }
    let misfits = cx.update(|_, cx| inner.read(cx).chat_transcript().misfits());
    assert!(misfits.is_empty(), "the new row painted at an unmeasured height: {misfits:?}");
}

/// #LOGS-10: the conversation cards whose calls sit above the loaded
/// rows (the head) are rows of the document's window, one each: only the
/// ones near the viewport lay out, never all of them inside the first
/// row; once settled, each lays out at its measured height (a card's
/// surface builds a frame after it first shows, as an anchored one's).
#[gpui::test]
fn head_cards_are_windowed_rows_above_the_first(cx: &mut gpui::TestAppContext) {
    use sync::ShapeRow as _;
    const CARDS: usize = 120;
    seed_agent_chat("Hey", cx);
    cx.update(|cx| {
        let collections = Store::global(cx).collections().clone();
        collections.messages.update(cx, |collection, cx| {
            for n in 0..CARDS {
                let message: MessageRow = serde_json::from_value(serde_json::json!({
                    "id": format!("card{n:02}"), "conversation_id": "c1", "session_id": "r1", "author_kind": "agent", "body": "",
                    "created_at": format!("2026-11-04T{:02}:{:02}:30.000Z", 10 + n / 60, n % 60),
                    "card": {"kind": "surface", "title": "Report", "surface": {"version": "1.0",
                        "root": {"id": "root", "component": "Stack", "children": [{"id": "n", "component": "StatTile", "props": {"label": "New", "value": format!("{n}")}}]}}},
                }))
                .unwrap();
                collection.seed(message.key(), message);
            }
            cx.notify();
        });
    });
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let mut events = vec![steer::ViewerEvent::Phase(steer::ViewerPhase::Live)];
    for n in 0..4u64 {
        events.push(steer::ViewerEvent::Activity(2 * n + 1, steer::ActivityEvent::user_message("Ship the fix")));
        events.push(steer::ViewerEvent::Activity(2 * n + 2, steer::ActivityEvent::narration("All green.")));
    }
    apply_events(&view, events, cx);
    settle_frames(cx);
    let card_rows = |cx: &mut gpui::VisualTestContext| {
        let document = chat_document(&view, cx);
        cx.update(|_, cx| {
            let document = document.read(cx);
            document
                .placed_nodes()
                .iter()
                .filter(|node| node.component == "Embed" && !node.removed && !node.hidden && node.id.starts_with("chat_row_host.card-"))
                .filter_map(|node| Some((node.id.clone(), document.frame(node.index)?)))
                .collect::<Vec<_>>()
        })
    };
    // At the newest row, the head cards above the window are not laid out.
    assert!(card_rows(cx).len() < CARDS, "{} of {CARDS} head cards laid out", card_rows(cx).len());
    // Up to the top: they lay out as rows of their own, a window of them.
    for _ in 0..80 {
        wheel_chat(&view, 2_000., cx);
        settle_frames(cx);
    }
    let rows = card_rows(cx);
    assert!(!rows.is_empty() && rows.len() < CARDS, "a window of the head cards: {}", rows.len());
    let inner = chat_inner(&view, cx);
    for (id, frame) in &rows {
        let measured = cx.update(|_, cx| inner.read(cx).chat_transcript().host_height(id));
        assert_eq!(measured, Some(frame.h), "{id} at its measured height");
    }
}

/// #EDE-65 lane O FOLLOW (the old list's `FollowMode::Tail`): while the
/// reader is at the bottom a new row keeps the transcript at its bottom
/// in the SAME frame; a wheel up stops following (a new row leaves the
/// reader where they are); back at the bottom it follows again.
#[gpui::test]
fn the_chat_tab_follows_its_newest_row_in_the_frame_it_arrives(cx: &mut gpui::TestAppContext) {
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let line = "A line of the agent's narration that wraps once or twice in the reading column of the chat, so rows differ.";
    let mut events = vec![steer::ViewerEvent::Phase(steer::ViewerPhase::Live)];
    for n in 0..40u64 {
        events.push(steer::ViewerEvent::Activity(2 * n + 1, steer::ActivityEvent::tool("Bash", Some(format!("step {n}")))));
        events.push(steer::ViewerEvent::Activity(2 * n + 2, steer::ActivityEvent::narration(&line.repeat(1 + (n % 3) as usize))));
    }
    apply_events(&view, events, cx);
    settle_frames(cx);
    assert!(chat_at_bottom(&view, cx), "it opens at the bottom: {:?}", chat_extent(&view, cx));
    let mut seq = 100;
    let mut arrive = |kind: u64, view: &Entity<SessionChatScreenView>, cx: &mut gpui::VisualTestContext| {
        seq += 1;
        let event = if kind % 2 == 0 { steer::ActivityEvent::tool("Bash", Some(format!("more {seq}"))) } else { steer::ActivityEvent::narration(&line.repeat(3)) };
        apply_events(view, vec![steer::ViewerEvent::Activity(seq, event)], cx);
    };
    // (The update that lands a row draws its frame: checked right after
    // it, and after one more.)
    for kind in 0..4 {
        arrive(kind, &view, cx);
        assert!(chat_at_bottom(&view, cx), "row {kind}: at the bottom on the frame it arrived: {:?}", chat_extent(&view, cx));
        one_frame(cx);
        assert!(chat_at_bottom(&view, cx), "row {kind}: still at the bottom: {:?}", chat_extent(&view, cx));
        cx.run_until_parked();
    }
    wheel_chat(&view, 300., cx);
    settle_frames(cx);
    assert!(!chat_follows(&view, cx), "a wheel up stops following");
    // The reader's view stays put (the estimated rows far above may
    // move the offset; what is on screen does not move).
    let document = chat_document(&view, cx);
    let list_top = cx.update(|_, cx| document.read(cx).painted_bounds(crate::chat_tab_transcript::SCROLL)).expect("painted").top();
    let (y, _, id) = painted_markdowns(&document, cx).into_iter().find(|(y, _, _)| *y >= f32::from(list_top)).expect("a bubble on screen");
    arrive(1, &view, cx);
    for _ in 0..2 {
        let now = painted_markdowns(&document, cx).into_iter().find(|(_, _, painted)| *painted == id).map(|(y, _, _)| y);
        // Within the keep engine's own half-pixel hold (`keep.rs` `hold`:
        // `<= 0.5` counts as in place; #EXP-1782's transcript ends at the
        // Dock band's top, so a re-measured row above can land on it).
        assert!(now.is_some_and(|now| (now - y).abs() <= 0.5), "a reader above stays put: {y} -> {now:?}");
        one_frame(cx);
    }
    assert!(!chat_at_bottom(&view, cx), "not pulled to the bottom");
    cx.run_until_parked();
    wheel_chat(&view, -1_000_000., cx);
    settle_frames(cx);
    assert!(chat_follows(&view, cx), "back at the bottom it follows again");
    arrive(0, &view, cx);
    assert!(chat_at_bottom(&view, cx), "following again: {:?}", chat_extent(&view, cx));
    one_frame(cx);
    assert!(chat_at_bottom(&view, cx), "following again: {:?}", chat_extent(&view, cx));
}

/// #EXP-1782: the transcript ends at the Dock band's top edge; a reader
/// scrolled up while FIFTY rows land below stays within the keep
/// engine's half pixel of where they were: the hold never accumulates.
#[gpui::test]
fn a_reader_above_does_not_drift_while_fifty_rows_land(cx: &mut gpui::TestAppContext) {
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let line = "A line of the agent's narration that wraps once or twice in the reading column of the chat, so rows differ.";
    let mut events = vec![steer::ViewerEvent::Phase(steer::ViewerPhase::Live)];
    for n in 0..40u64 {
        events.push(steer::ViewerEvent::Activity(2 * n + 1, steer::ActivityEvent::tool("Bash", Some(format!("step {n}")))));
        events.push(steer::ViewerEvent::Activity(2 * n + 2, steer::ActivityEvent::narration(&line.repeat(1 + (n % 3) as usize))));
    }
    apply_events(&view, events, cx);
    settle_frames(cx);
    wheel_chat(&view, 300., cx);
    settle_frames(cx);
    assert!(!chat_follows(&view, cx), "a wheel up stops following");
    let document = chat_document(&view, cx);
    let list_top = cx.update(|_, cx| document.read(cx).painted_bounds(crate::chat_tab_transcript::SCROLL)).expect("painted").top();
    let (y, _, id) = painted_markdowns(&document, cx).into_iter().find(|(y, _, _)| *y >= f32::from(list_top)).expect("a bubble on screen");
    for seq in 100..150u64 {
        let event = if seq % 2 == 0 { steer::ActivityEvent::tool("Bash", Some(format!("more {seq}"))) } else { steer::ActivityEvent::narration(&line.repeat(1 + (seq % 3) as usize)) };
        apply_events(&view, vec![steer::ViewerEvent::Activity(seq, event)], cx);
        one_frame(cx);
        let now = painted_markdowns(&document, cx).into_iter().find(|(_, _, painted)| *painted == id).map(|(y, _, _)| y);
        assert!(now.is_some_and(|now| (now - y).abs() <= 0.5), "row {seq}: a reader above stays put: {y} -> {now:?}");
    }
    settle_frames(cx);
    let now = painted_markdowns(&document, cx).into_iter().find(|(_, _, painted)| *painted == id).map(|(y, _, _)| y);
    assert!(now.is_some_and(|now| (now - y).abs() <= 0.5), "after fifty rows: {y} -> {now:?}");
    assert!(!chat_at_bottom(&view, cx), "not pulled to the bottom");
}

/// #EDE-65 lane O PAGING: the reader scrolled to the top of the window
/// (the paging row painted): the older rows load ABOVE them and the row
/// they were looking at stays exactly where it was on screen.
#[gpui::test]
fn older_rows_loading_keep_the_readers_row_in_place(cx: &mut gpui::TestAppContext) {
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let total = domain::contract::STEER_FEED_WINDOW as u64 + 120;
    // Narration and tool rows alternating (bubbles and host rows).
    let events: Vec<steer::ViewerEvent> = (0..total)
        .map(|n| {
            let event = if n % 2 == 0 {
                steer::ActivityEvent::tool("Bash", Some(format!("step {n}")))
            } else if n % 3 == 0 {
                steer::ActivityEvent::narration(&format!("n{n} {}", "and a longer line that wraps in the column ".repeat(4)))
            } else {
                steer::ActivityEvent::narration(&format!("n{n}"))
            };
            steer::ViewerEvent::Activity(n + 1, event)
        })
        .collect();
    apply_events(&view, events, cx);
    settle_frames(cx);
    let document = chat_document(&view, cx);
    let number = |text: &str| text.strip_prefix('n').and_then(|rest| rest.split(' ').next()).and_then(|n| n.parse::<u64>().ok());
    // To the top: the paging row paints and the older rows load (the
    // update that dispatches the wheel draws those frames).
    wheel_chat(&view, 10_000_000., cx);
    settle_frames(cx);
    // The reader was at the top: the window's first row right under the
    // paging row (8 px). The older rows came in ABOVE it, and it is
    // exactly where it was.
    let list_top = f32::from(cx.update(|_, cx| document.read(cx).painted_bounds(crate::chat_tab_transcript::SCROLL)).expect("painted").top());
    let rows: Vec<f32> = cx.update(|_, cx| {
        let document = document.read(cx);
        let mut ys: Vec<f32> = document
            .placed_nodes()
            .iter()
            .filter(|node| !node.removed && !node.hidden && node.id.starts_with("chat_row.r"))
            .filter_map(|node| document.painted_bounds(&node.id).map(|b| f32::from(b.top())))
            .filter(|y| *y >= list_top - 0.5)
            .collect();
        ys.sort_by(f32::total_cmp);
        ys
    });
    let first = rows.first().copied().expect("rows on screen");
    assert!((first - (list_top + 8.)).abs() < 0.5, "the reader's row stays 8 px under the top: {first} vs {list_top}");
    let first_bubble = painted_markdowns(&document, cx).into_iter().find(|(y, _, _)| *y >= list_top).map(|(_, text, _)| text).expect("a bubble");
    assert_eq!(number(&first_bubble), Some(121), "the old window's first bubble leads the screen: {first_bubble:?}");
    assert!(chat_extent(&view, cx).0 > 100., "the older rows came in above it: {:?}", chat_extent(&view, cx));
}

/// EXP-1228: a right press on an agent chat's bubbles opens THE
/// transcript menu (Copy): the Chat tab is the root's session view.
#[gpui::test]
fn a_right_press_on_an_agent_chat_opens_the_transcript_menu(cx: &mut gpui::TestAppContext) {
    seed_agent_chat("Hey, what's up?", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    stream_reply(&view, "Hey, what's up?", cx);
    for _ in 0..3 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    let bounds = bubble_text_bounds(&view, "Hey, what's up?", cx);
    let opens = || crate::steer_viewer::TRANSCRIPT_MENU_OPENS.with(|opens| opens.get());
    let before = opens();
    cx.simulate_mouse_down(
        bounds.origin + gpui::point(px(4.), px(4.)),
        gpui::MouseButton::Right,
        gpui::Modifiers::default(),
    );
    assert_eq!(opens(), before + 1, "the right press opens the transcript menu");
}

/// EXP-1739: real chat text (bold, code spans, paragraphs, a list) swept
/// with the pointer in the chat screen (the root's session view), under the window's selection
/// layer and the shell's cached dock: a right press hands the selection
/// to Copy, a code span as its code (it paints over a placeholder of
/// non-breaking spaces, which copied as blank: Copy stayed disabled).
/// #EXP-1732: the session view's bubble wraps at its own width (a code
/// span never breaks: it moves to the next line whole), so the sweeps
/// find each line by probing instead of fixed offsets.
#[gpui::test]
fn a_right_press_on_selected_chat_text_enables_copy(cx: &mut gpui::TestAppContext) {
    use gpui::{Modifiers, MouseButton, Pixels, Render, StyleRefinement, VisualTestContext};

    /// The shell's shape: the dock cached under the Root's selection layer.
    struct Shell(Entity<SessionChatScreenView>);
    impl Render for Shell {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let _span = tracing::trace_span!("render", view = "Shell").entered();
            div()
                .size_full()
                .child(gpui_base::TextSelectionLayer)
                .child(gpui::AnyView::from(self.0.clone()).cached(StyleRefinement::default().size_full()))
        }
    }
    const CODE: &str = "curl -fsSL https://exponential.at/desktop/setup.sh | sudo sh";
    const REPLY: &str = "**Package repos:** yes. `pkg.exponential.at` is a small server.\n\n`curl -fsSL https://exponential.at/desktop/setup.sh | sudo sh` installs it.\n\n- **Phone writes:** live test still running.";
    seed_agent_chat(REPLY, cx);
    let (shell, cx) = cx.add_window_view(|window, cx| Shell(cx.new(|cx| SessionChatScreenView::new("r1".to_string(), window, cx))));
    let cx: &mut VisualTestContext = cx;
    let view = shell.read_with(cx, |shell, _| shell.0.clone());
    stream_reply(&view, REPLY, cx);
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    // #EXP-1736: the bubble sits under its sender's avatar + name line, so
    // the sweeps measure from the bubble's own text block.
    let body = bubble_text_bounds(&view, REPLY, cx);
    let text = |x: f32, y: f32| body.origin + gpui::point(px(x), px(y));
    // Right-click Copy's text after sweeping `from` → `to` ("" = disabled).
    let copy_after_sweep = |from: gpui::Point<Pixels>, to: gpui::Point<Pixels>, cx: &mut VisualTestContext| {
        let off = gpui::point(px(4.), px(4.));
        cx.simulate_mouse_down(off, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(off, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_down(to, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(to, MouseButton::Right, Modifiers::default());
        cx.run_until_parked();
        crate::steer_viewer::TRANSCRIPT_MENU_TEXT.with(|text| text.borrow().clone())
    };
    // The bubble's lines, probed: a sweep across each band of the text
    // block (past its right edge = to the line's end).
    let first = 10.;
    let prose = copy_after_sweep(text(0., first), text(144., first), cx);
    assert!(prose.starts_with("Package"), "prose: {prose:?}");
    let line_of = |needle: &str, cx: &mut VisualTestContext| {
        (1..40)
            .map(|band| band as f32 * 8.)
            .find(|&y| {
                let line = copy_after_sweep(text(0., y), text(1000., y), cx);
                line.trim_start_matches(|c: char| !c.is_alphanumeric()).starts_with(needle)
            })
            .unwrap_or_else(|| panic!("a line starts with {needle:?}"))
    };
    let second = line_of("curl", cx);
    // A sweep INSIDE the code span (it leads its line) copies its code.
    let code = copy_after_sweep(text(20., second), text(120., second), cx);
    assert_eq!(code, CODE, "a code span copies its code");
    let all = copy_after_sweep(text(0., first), text(f32::from(body.size.width) - 2., f32::from(body.size.height) - 8.), cx);
    for part in ["Package repos:", "pkg.exponential.at is a small server.", "curl -fsSL https://exponential.at/desktop/setup.sh | sudo sh installs it", "Phone writes: live test"] {
        assert!(all.contains(part), "multi-paragraph Copy carries {part:?}: {all:?}");
    }
    assert!(!all.contains('\u{a0}'), "no placeholder spaces: {all:?}");
}

/// chats.json THE WAY BACK, the desktop's whole path: an agent's chat, a
/// card opening a chat it started and one opening
/// its own child: each lands with a Back to the chat; the same screens
/// reached another way wear none, nor does a session opened in place.
#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds reads gpui debug selectors (debug_assertions only)")]
fn a_session_opened_from_an_agent_chat_has_a_way_back(cx: &mut gpui::TestAppContext) {
    use sync::ShapeRow as _;
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
        let store = Store::open(cx, None, None);
        cx.set_global(store);
        crate::queries::set_own_device_id_for_test("d1", cx);
        let collections = Store::global(cx).collections().clone();
        let session = |id: &str, root: &str, parent: Option<&str>, agent: Option<&str>| -> SessionRow {
            serde_json::from_value(serde_json::json!({
                "id": id,
                "team_id": "t1",
                "root_id": root,
                "parent_id": parent,
                "agent_id": agent,
                "status": "idle",
                "shared": true,
                "created_at": "2026-11-04T09:00:00.000Z",
                "updated_at": "2026-11-04T09:00:00.000Z",
            }))
            .unwrap()
        };
        collections.sessions.update(cx, |collection, cx| {
            for row in [
                session("chat", "chat", None, Some("ag1")),
                session("chat-child", "chat", Some("chat"), None),
                session("plain-chat", "plain-chat", None, None),
                session("plain-chat-child", "plain-chat", Some("plain-chat"), None),
            ] {
                collection.seed(row.key(), row);
            }
            cx.notify();
        });
        let conversation: domain::rows::ConversationRow = serde_json::from_value(serde_json::json!({
            "id": "c1",
            "session_id": "chat",
            "created_at": "2026-11-04T09:00:00.000Z",
        }))
        .unwrap();
        collections.conversations.update(cx, |collection, cx| {
            collection.seed(conversation.key(), conversation);
            cx.notify();
        });
    });
    const BACK: &str = "chat-back-link";
    let chat = Screen::Agent { agent_id: "ag1".into() };
    let plain = Screen::Chat { session_id: "plain-chat".into() };
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("plain-chat".to_string(), window, cx));
    let draw = |cx: &mut gpui::VisualTestContext| {
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
    };
    let screen_on_show = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| crate::navigation::nav_for_window(window, cx).read(cx).screen().cloned())
    };
    let start = chat.clone();
    cx.update(|window, cx| {
        crate::navigation::nav_for_window(window, cx);
        crate::navigation::navigate(window, cx, start);
    });

    // A child of the chat is no in-place tab: its own screen, whose header
    // is the way back to the chat.
    cx.update(|_, cx| {
        assert_eq!(crate::screens::in_place_root("chat-child", cx), None);
        assert_eq!(crate::navigation::session_screen_for("chat-child", cx), Screen::Session { session_id: "chat-child".into() });
    });

    // The rail's chat: no Back.
    let rail = plain.clone();
    cx.update(|window, cx| crate::navigation::navigate(window, cx, rail));
    draw(cx);
    assert!(cx.debug_bounds(BACK).is_none());
    cx.update(|window, cx| crate::navigation::go_back(window, cx));
    assert_eq!(screen_on_show(cx), Some(chat.clone()));

    // The chat's card opens the chat: the Back, which returns.
    cx.update(|window, cx| open_session_card("plain-chat", window, cx));
    assert_eq!(screen_on_show(cx), Some(plain.clone()));
    draw(cx);
    assert!(cx.debug_bounds(BACK).is_some());
    cx.update(|window, cx| assert_eq!(crate::navigation::session_back_screen(window, cx), Some(chat.clone())));
    cx.update(|window, cx| crate::navigation::go_back(window, cx));
    assert_eq!(screen_on_show(cx), Some(chat.clone()));

    // A session of the chat on show opens in place: its strip returns.
    let rail = plain.clone();
    cx.update(|window, cx| crate::navigation::navigate(window, cx, rail));
    cx.update(|window, cx| open_session_card("plain-chat-child", window, cx));
    assert_eq!(screen_on_show(cx), Some(Screen::Session { session_id: "plain-chat-child".into() }));
    cx.update(|window, cx| assert_eq!(crate::navigation::session_back_screen(window, cx), None));
    cx.update(|window, cx| crate::navigation::go_back(window, cx));

    // An opened plan keeps the link's Back and wears its own `‹`.
    cx.update(|window, cx| crate::navigation::go_back(window, cx));
    assert_eq!(screen_on_show(cx), Some(chat.clone()));
    cx.update(|window, cx| open_session_card("plain-chat", window, cx));
    cx.update(|_, cx| {
        let collections = Store::global(cx).collections().clone();
        let conversation: domain::rows::ConversationRow = serde_json::from_value(serde_json::json!({
            "id": "c2",
            "session_id": "plain-chat",
            "created_at": "2026-11-04T09:00:00.000Z",
        }))
        .unwrap();
        collections.conversations.update(cx, |collection, cx| {
            collection.seed(conversation.key(), conversation);
            cx.notify();
        });
        let message: MessageRow = serde_json::from_value(serde_json::json!({
            "id": "m1",
            "conversation_id": "c2",
            "session_id": "plain-chat",
            "author_kind": "agent",
            "body": "",
            "card": { "kind": "plan", "pages": [{"text": "# Ship it"}], "decision": null },
            "created_at": "2026-11-04T10:00:00.000Z",
        }))
        .unwrap();
        collections.messages.update(cx, |collection, cx| {
            collection.seed(message.key(), message);
            cx.notify();
        });
    });
    draw(cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.open_item(ChatOpened::Plan("m1".into()), window, cx)));
    draw(cx);
    // #EXP-2295: the plan is a pushed page: its own header (‹ + Plan)
    // replaces the chat's, nothing beside it.
    assert!(cx.debug_bounds(SESSION_SCREEN.test_ids.beside.as_str()).is_none(), "no beside");
    assert!(cx.debug_bounds("session-item-header").is_some(), "the plan's own header");
    assert!(cx.debug_bounds(BACK).is_none(), "the item header replaces the chat header");
    cx.update(|window, cx| view.update(cx, |view, cx| view.close_item(window, cx)));
    draw(cx);
    assert!(cx.debug_bounds("session-item-header").is_none());
    assert!(cx.debug_bounds(BACK).is_some());
}

/// chats.json THE WAY BACK: an agent's chat reached through a link
/// (a cross-session bubble, #EXP-1736), wears the Back in THE agent header.
#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds reads gpui debug selectors (debug_assertions only)")]
fn an_agent_chat_without_a_strip_wears_the_links_back(cx: &mut gpui::TestAppContext) {
    use sync::ShapeRow as _;
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
        let store = Store::open(cx, None, None);
        cx.set_global(store);
        crate::queries::set_own_device_id_for_test("d1", cx);
        let collections = Store::global(cx).collections().clone();
        let root: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "chat",
            "team_id": "t1",
            "root_id": "chat",
            "agent_id": "ag1",
            "status": "idle",
            "shared": true,
            "created_at": "2026-11-04T09:00:00.000Z",
            "updated_at": "2026-11-04T09:00:00.000Z",
        }))
        .unwrap();
        collections.sessions.update(cx, |collection, cx| {
            collection.seed(root.key(), root);
            cx.notify();
        });
        let conversation: domain::rows::ConversationRow = serde_json::from_value(serde_json::json!({
            "id": "c1",
            "session_id": "chat",
            "created_at": "2026-11-04T09:00:00.000Z",
        }))
        .unwrap();
        collections.conversations.update(cx, |collection, cx| {
            collection.seed(conversation.key(), conversation);
            cx.notify();
        });
    });
    let (_view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("chat".to_string(), window, cx));
    let draw = |cx: &mut gpui::VisualTestContext| {
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
    };
    draw(cx);
    assert!(cx.debug_bounds("chat-back-link").is_none(), "nothing to return to");
    cx.update(|window, cx| {
        crate::navigation::nav_for_window(window, cx);
        crate::navigation::navigate(window, cx, Screen::Chat { session_id: "other".into() });
        crate::navigation::open_session_link("chat", window, cx);
    });
    draw(cx);
    assert!(cx.debug_bounds("chat-back-link").is_some(), "the link's Back");
}

#[test]
fn the_chat_menu_rows() {
    assert_eq!(chat_menu_rows(None), vec![ChatMenuRow::LinkIssue, ChatMenuRow::NewIssue]);
    assert_eq!(
        chat_menu_rows(Some("EXP-1270")),
        vec![
            ChatMenuRow::LinkIssue,
            ChatMenuRow::NewIssue,
            ChatMenuRow::Separator,
            ChatMenuRow::Unlink("EXP-1270".into()),
        ]
    );
    assert_eq!(unlink_label("EXP-1270"), "Unlink EXP-1270");
}

/// Never "not found" while the sync has not settled, the root is there,
/// or before the grace passed.
#[test]
fn chat_not_found_waits_for_the_sync_and_the_grace() {
    let late = MISSING_GRACE + Duration::from_millis(1);
    assert!(!chat_not_found(false, false, late));
    assert!(!chat_not_found(true, true, late));
    assert!(!chat_not_found(true, false, Duration::from_secs(1)));
    assert!(chat_not_found(true, false, late));
}

/// EXP-1309: every chat text (messages, plans, questions, Guide
/// sections) chips BARE `FB-8` tokens, like web `ChatMarkdown`'s
/// `bareIssueRefs` and the steering feed (EXP-760).
#[test]
fn chat_texts_chip_bare_identifiers() {
    assert!(chat_text_resolver("team-1").bare);
}

/// EXP-1317: the X lives only on the author's queued row, and its id
/// (so its tooltip state) changes when the row flips queued → consumed.
#[test]
fn the_unqueue_x_dies_with_the_queued_state() {
    assert!(unqueue_offered(true, true));
    assert!(!unqueue_offered(false, true), "a consumed row carries no X");
    assert!(!unqueue_offered(true, false), "only the author's");
    assert_ne!(
        unqueue_button_id("chat-unqueue", "m-1", true),
        unqueue_button_id("chat-unqueue", "m-1", false)
    );
    assert_ne!(
        unqueue_button_id("chat-unqueue", "m-1", true),
        unqueue_button_id("chat-unqueue", "m-2", true)
    );
}

#[test]
fn the_copy_never_names_the_old_word() {
    for copy in [
        LINK_ISSUE_LABEL,
        NEW_ISSUE_LABEL,
        SESSION_CHAT.copy.placeholder.as_str(),
        SESSION_CHAT.copy.conversation.as_str(),
    ] {
        assert!(!copy.to_lowercase().contains("thread"), "{copy}");
    }
    assert_eq!(in_chat_label("Offline sync plan"), "In Offline sync plan");
    for option in domain::ask_dock::plan_options() {
        assert!(!option.label.to_lowercase().contains("thread"), "{}", option.label);
    }
}

/// #EDE-65 lane O: the Chat tab drawn HEADLESS under the platform's real
/// text system, one picture (the inner loop for its look). Run with
/// `EXP_CHAT_SHOTS=/tmp/chat cargo test -p ui -- --ignored chat_tab_picture --nocapture`.
#[test]
#[ignore]
fn chat_tab_picture() {
    use std::sync::Arc;
    use sync::ShapeRow as _;
    let dir = std::env::var("EXP_CHAT_SHOTS").expect("EXP_CHAT_SHOTS = the output folder");
    let mut cx = gpui::HeadlessAppContext::with_platform(
        crate::test_text_system(),
        Arc::new(gpui_component_assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
        let store = Store::open(cx, None, None);
        cx.set_global(store);
        crate::queries::set_own_device_id_for_test("d1", cx);
        let collections = Store::global(cx).collections().clone();
        let root: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "r1", "team_id": "t1", "root_id": "r1", "agent_id": "ag1", "status": "idle", "shared": true,
            "title": "Triage", "device_id": "d2", "computer_use": true,
            "created_at": "2026-11-04T09:00:00.000Z", "updated_at": "2026-11-04T09:00:00.000Z",
        }))
        .unwrap();
        collections.sessions.update(cx, |c, cx| {
            c.seed(root.key(), root);
            cx.notify();
        });
        let agent: domain::rows::AgentDefRow = serde_json::from_value(serde_json::json!({
            "id": "ag1", "team_id": "t1", "name": "Triage", "icon": "bug", "color": "#a855f7",
        }))
        .unwrap();
        collections.agents.update(cx, |c, cx| {
            c.seed(agent.key(), agent);
            cx.notify();
        });
        // #FEED-316: the agent's device offers Computer use, so the "+"
        // menu carries its switch row (`chat-composer-menu`).
        let device: domain::rows::DeviceRow = serde_json::from_value(serde_json::json!({
            "id": "dev2", "device_id": "d2", "label": "mint", "caps": [coding::doctor::COMPUTER_USE_RUN_CAP],
            "doctor": {"checkedAt": "2026-11-04T09:00:00.000Z", "items": [{"key": "computer_use", "group": "computer_use", "state": "ok"}]},
        }))
        .unwrap();
        collections.devices.update(cx, |c, cx| {
            c.seed(sync::protocol::RowKey::Single(device.id.clone()), device);
            cx.notify();
        });
        let board: domain::rows::Board = serde_json::from_value(serde_json::json!({"id": "b1", "team_id": "t1", "name": "Product Feedback", "slug": "fb", "prefix": "FB", "sort_order": 0})).unwrap();
        collections.boards.update(cx, |c, cx| {
            c.seed(board.key(), board);
            cx.notify();
        });
        for (id, n, title) in [("i3", 3, "Syntax highlighting ships every language in the editor bundle"), ("i8", 8, "Editor takes seconds to open on older phones"), ("i9", 9, "Screenshots attached to feedback are cut off on Android")] {
            let issue: domain::rows::Issue = serde_json::from_value(serde_json::json!({"id": id, "board_id": "b1", "number": n, "identifier": format!("FB-{n}"), "title": title, "status": "backlog"})).unwrap();
            collections.issues.update(cx, |c, cx| {
                c.seed(issue.key(), issue);
                cx.notify();
            });
        }
    });
    let long = vec![
        steer::ViewerEvent::Phase(steer::ViewerPhase::Live),
        steer::ViewerEvent::Activity(1, steer::ActivityEvent::user_message("Check Product Feedback for new widget reports.")),
        steer::ViewerEvent::Activity(2, steer::ActivityEvent::tool("mcp__exponential__exponential_issues_list", Some("Product Feedback · 2 new".into()))),
        steer::ViewerEvent::Activity(3, steer::ActivityEvent::tool("mcp__exponential__exponential_issues_get", Some("FB-8".into()))),
        steer::ViewerEvent::Activity(4, steer::ActivityEvent::tool("mcp__exponential__exponential_issues_get", Some("FB-9".into()))),
        steer::ViewerEvent::Activity(5, steer::ActivityEvent::narration("Two new widget reports on Product Feedback.\nFB-8 is a duplicate of FB-3, merged it. FB-9 needs code, so I started a chat:")),
        steer::ViewerEvent::Activity(6, steer::ActivityEvent::tool("mcp__exponential__exponential_sessions_send", Some("Sort today's widget reports".into()))),
        steer::ViewerEvent::Activity(7, steer::ActivityEvent::user_message("Message from Release (session s9): The 2.4 build is green, ship it?")),
        steer::ViewerEvent::Activity(8, steer::ActivityEvent::user_message("Label the Android ones too, and check the board every hour.")),
        steer::ViewerEvent::Activity(9, steer::ActivityEvent::tool("Grep", Some("subscribeShapes( · 6 matches across 3 files".into()))),
        steer::ViewerEvent::Activity(10, steer::ActivityEvent::narration("Done, 3 issues labelled android.")),
    ];
    let short = vec![
        steer::ViewerEvent::Phase(steer::ViewerPhase::Live),
        steer::ViewerEvent::Activity(1, steer::ActivityEvent::user_message("Label the Android ones too, and check the board every hour.")),
        steer::ViewerEvent::Activity(2, steer::ActivityEvent::tool("mcp__exponential__exponential_issues_list", Some("search: android · 3 issues".into()))),
        steer::ViewerEvent::Activity(3, steer::ActivityEvent::narration("Done, 3 issues labelled android. The board now carries the android label on every report that names a phone, and the hourly check runs from the next full hour on, so a new report never waits longer than an hour.")),
    ];
    // #EXP-1841: a chat composer with an attached image: the launch
    // composer's `[Image #1]` at the caret.
    let picture = {
        let mut png = Vec::new();
        let pixels = image::RgbaImage::from_fn(96, 64, |x, y| image::Rgba([40 + (x * 2) as u8, 90 + y as u8, 200, 255]));
        image::DynamicImage::ImageRgba8(pixels).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).expect("a PNG");
        png
    };
    // #EXP-1888: a bubble never folds: a long reply (a base64 token in it), a
    // long relay and a long own message, each drawn whole.
    let long_answer = vec![
        steer::ViewerEvent::Phase(steer::ViewerPhase::Live),
        steer::ViewerEvent::Activity(1, steer::ActivityEvent::user_message("Here is the log from the failing run:\nline 1: shape subscribe deferred\nline 2: shape subscribe deferred\nline 3: shape subscribe deferred\nline 4: shape subscribe deferred\nline 5: shape subscribe deferred\nline 6: shape subscribe deferred\nline 7: shape subscribe deferred\nline 8: shape subscribe deferred\nline 9: shape subscribe deferred\nline 10: shape subscribe deferred")),
        steer::ViewerEvent::Activity(2, steer::ActivityEvent::narration("Cold start: where the 660 ms went (Pixel 6a, 20 cold runs):\n\n1. **Sync bootstrap**: 410 ms on the main thread before the first frame, now deferred until after it.\n2. **Board snapshot cache**: the last board paints at launch, visible at 380 ms.\n3. **Highlighting bundle**: 120 ms of grammar parsing, moved behind the first editor open.\n4. **Fonts**: 60 ms for weights the launch screen never uses, trimmed.\n5. **Shapes**: the four the board needs open first, the other seven after idle.\n\nResult: 740 ms median on the Galaxy A54, 690 ms on the Pixel 6a, both under the 800 ms target.\n\nThe trace, gzip + base64, for Perfetto:\nH4sIAAAAAAAAA+1d63LbOJbuz1bNO+Cyuqfb2W7Ldu+4pqtYU7Ilx7atjGnFsW+7NpXSFCVTlpSJp+FP4ihP4HyMjgnzEdRyezWTYF05thOrv6nMOpTqXWyRmK3YBWHbtL6uYhD4+zwF5ycxYVx+mJ4zgE5f2pM4OJbEQIrhXo3zHqm+Of87Fq2Zu5Pbi98wVK2ZqjHjb3kmd56NhYKsUKdz8rpOqahbCSSnmRbW4fe7O3pBcUo9EvDVUTj5jJ2qwlYzaL8bVSbk9LhEfMzlfE7c19HbjstuCGgdLXwUAHU1vdFnQ1cGzdQZy4l1Un5L9cWgCU9iZPA9DgbCubFGEs2ThbhgM8vOXdtnwsmrewFSbcpjvTDKbq4VfQ8bQh9pewGSi9ngfCDOWj9jZ5qhPfbvEp36SAXWgWB0lhsN9rqrxuqSzZYzNLKvgfi6nC0MbB0Qcr8oiU8gW76ZiVCTwYtXYyNj7z2EJ4QRWQk6VFn0nWJ0J8qdSQDbP6hZD3BuEfm3TZJmlYB2T0g8bcKRhOMYmoRzGIo1y5H3J")),
    ];
    let image_events = short.clone();
    let menu_events = short.clone();
    let flip_events = short.clone();
    let jump_events = long.clone();
    let hint_events = long.clone();
    for (name, events, attach) in [("chat-tab-jump", jump_events, false), ("chat-tab-jump-hint", hint_events, false), ("chat-tab-long-answer", long_answer, false), ("chat-tab-long", long, false), ("chat-tab-short", short, false), ("chat-composer-menu", menu_events, false), ("chat-composer-switch-flipped", flip_events, false), ("chat-composer-image", image_events, true)] {
        let menu = name == "chat-composer-menu" || name == "chat-composer-switch-flipped";
        let window = cx
            .open_window(gpui::size(gpui::px(1100.), gpui::px(if name == "chat-tab-long-answer" { 1300. } else { 760. })), |window, cx| cx.new(|cx| SessionChatScreenView::new("r1".to_string(), window, cx)))
            .expect("a headless window");
        let view = window.root(&mut cx).expect("the view");
        cx.update_window(window.into(), |_, _, cx| {
            let inner = view.read(cx).root_view.read(cx).inner().clone();
            inner.update(cx, |inner, cx| inner.apply_events_for_test(events, cx));
        })
        .expect("events");
        for round in 0..6 {
            // #FEED-316: the "+" open on the Computer use switch.
            if menu && round == 2 {
                cx.update_window(window.into(), |_, window, cx| {
                    let inner = view.read(cx).root_view.read(cx).inner().clone();
                    assert!(inner.update(cx, |inner, cx| inner.open_composer_plus(None, window, cx)), "the + opens");
                })
                .expect("the menu opens");
            }
            // #FEED-345: the Computer use switch pressed: the menu stays
            // open on the flipped switch.
            if name == "chat-composer-switch-flipped" && round == 3 {
                cx.update_window(window.into(), |_, window, cx| {
                    let inner = view.read(cx).root_view.read(cx).inner().clone();
                    let document = inner.read(cx).composer_document().expect("the composer document");
                    let at = {
                        let document = document.read(cx);
                        let items = document.surface().layout_node(document.index_of("chat_plus").unwrap()).and_then(|node| node.props.get("items").cloned()).unwrap_or_default();
                        items.as_array().and_then(|items| items.iter().position(|item| item["value"] == "computer-use")).expect("the switch row")
                    };
                    let item = document.read(cx).index_of(&format!("chat_plus.item.{at}")).expect("the switch row drawn");
                    document.update(cx, |document, cx| document.press(item, window, cx));
                })
                .expect("the switch flips");
            }
            // #EXP-2520: the reader up in the history (THE jump circle),
            // then three rows land below (THE new-messages hint).
            if name.starts_with("chat-tab-jump") && round == 2 {
                cx.update_window(window.into(), |_, _, cx| {
                    let inner = view.read(cx).root_view.read(cx).inner().clone();
                    inner.update(cx, |inner, cx| {
                        inner.chat_transcript_mut_for_test().reveal(0, "top");
                        cx.notify();
                    });
                })
                .expect("scrolled up");
            }
            if name == "chat-tab-jump-hint" && round == 4 {
                cx.update_window(window.into(), |_, _, cx| {
                    let inner = view.read(cx).root_view.read(cx).inner().clone();
                    let more = (0..3u64).map(|n| steer::ViewerEvent::Activity(900 + n, steer::ActivityEvent::narration(format!("New reply {n}")))).collect();
                    inner.update(cx, |inner, cx| inner.apply_events_for_test(more, cx));
                })
                .expect("rows land");
            }
            if attach && round == 2 {
                let picture = picture.clone();
                cx.update_window(window.into(), |_, window, cx| {
                    let inner = view.read(cx).root_view.read(cx).inner().clone();
                    let document = inner.read(cx).composer_document().expect("the composer document");
                    document.update(cx, |document, cx| {
                        document.type_into("chat_composer", "please check", window, cx);
                        document.flush_field("chat_composer", None, window, cx);
                    });
                    inner.update(cx, |inner, cx| inner.stage_images(vec![("screenshot.png".into(), "image/png".into(), picture)], window, cx));
                })
                .expect("an image attached");
            }
            cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("a frame draws");
            cx.run_until_parked();
        }
        if menu {
            cx.update_window(window.into(), |_, _, cx| {
                let inner = view.read(cx).root_view.read(cx).inner().clone();
                let document = inner.read(cx).composer_document().expect("the composer document");
                let layers: Vec<String> = document.read(cx).layers().iter().map(|layer| layer.owner.clone()).collect();
                eprintln!("{name}: open layers {layers:?}");
                if name == "chat-composer-menu" {
                    assert_eq!(layers, vec!["chat_plus".to_string()], "the + menu is open");
                }
                // The menu AT REST: its enter animation has run.
                document.update(cx, |document, cx| document.advance_clock(std::time::Duration::from_secs(10), cx));
            })
            .expect("layers");
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("a frame draws");
        }
        // #EXP-2520: the jump circle AT REST (its enter fade has run).
        if name.starts_with("chat-tab-jump") {
            for _ in 0..2 {
                std::thread::sleep(std::time::Duration::from_millis(400));
                cx.update_window(window.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })
                .expect("a frame draws");
                cx.run_until_parked();
            }
        }
        let shot = cx.capture_screenshot(window.into()).expect("a capture");
        shot.save(format!("{dir}/{name}.png")).expect("saved");
    }
    std::mem::forget(cx);
}

/// #EXP-2550 (decision-card.json INLINE ANSWER FIELD) pictures: the
/// session screen with a waiting question card in its band; its "Other…"
/// field at rest, then expanded IN the card holding the typed answer (THE
/// composer below untouched). Run with `EXP_ANSWER_SHOTS=/tmp/answer cargo
/// test -p ui -- --ignored answer_field_pictures --nocapture`.
#[test]
#[ignore]
fn answer_field_pictures() {
    use std::sync::Arc;
    use sync::ShapeRow as _;
    let dir = std::env::var("EXP_ANSWER_SHOTS").expect("EXP_ANSWER_SHOTS = the output folder");
    let mut cx = gpui::HeadlessAppContext::with_platform(crate::test_text_system(), Arc::new(crate::shell_bench::Assets), gpui_platform::current_headless_renderer);
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
        let store = Store::open(cx, None, None);
        cx.set_global(store);
        crate::queries::set_own_device_id_for_test("d1", cx);
        let collections = Store::global(cx).collections().clone();
        let root: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "r1", "team_id": "t1", "root_id": "r1", "status": "waiting", "shared": true,
            "title": "WoW Bot", "device_id": "d2",
            "created_at": "2026-12-04T03:00:00.000Z", "updated_at": "2026-12-04T03:00:00.000Z",
        }))
        .unwrap();
        collections.sessions.update(cx, |c, cx| {
            c.seed(root.key(), root);
            cx.notify();
        });
        let message: domain::rows::MessageRow = serde_json::from_value(serde_json::json!({
            "id": "q1", "conversation_id": "r1", "session_id": "r1", "author_kind": "agent",
            "created_at": "2026-12-04T03:01:00.000Z",
            "card": {
                "kind": "question",
                "question": "Which login flow should the bot use for the WoW account? The current one breaks with the new launcher, so pick the one to build first or describe another.",
                "options": ["Battle.net token", "Password + authenticator"],
                "optionDescriptions": ["Reuse the launcher's token file", null],
                "multi": false,
                "custom": true,
            },
        }))
        .unwrap();
        collections.messages.update(cx, |c, cx| {
            c.seed(message.key(), message);
            cx.notify();
        });
    });
    let events = vec![
        steer::ViewerEvent::Phase(steer::ViewerPhase::Live),
        steer::ViewerEvent::Activity(1, steer::ActivityEvent::user_message("The bot can't log in since the launcher update. Fix it.")),
        steer::ViewerEvent::Activity(2, steer::ActivityEvent::tool("Grep", Some("login( · 4 matches across 2 files".into()))),
        steer::ViewerEvent::Activity(3, steer::ActivityEvent::narration("The launcher now stores a session token instead of the password prompt. Two ways forward, I need you to pick one.")),
    ];
    let window = cx
        .open_window(gpui::size(gpui::px(1100.), gpui::px(820.)), |window, cx| cx.new(|cx| SessionChatScreenView::new("r1".to_string(), window, cx)))
        .expect("a headless window");
    let view = window.root(&mut cx).expect("the view");
    let inner = cx.update(|cx| view.read(cx).root_view.read(cx).inner().clone());
    cx.update(|cx| inner.update(cx, |inner, cx| inner.apply_events_for_test(events, cx)));
    let frames = |cx: &mut gpui::HeadlessAppContext| {
        for _ in 0..6 {
            cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("a frame draws");
            cx.run_until_parked();
        }
    };
    frames(&mut cx);
    let shot = cx.capture_screenshot(window.into()).expect("a capture");
    shot.save(format!("{dir}/desktop-answer-field-rest.png")).expect("saved");
    // The card's "Other…" field focused (a click) and typed into.
    cx.update_window(window.into(), |_, window, cx| {
        let state = crate::plan_card::field_state("q1", crate::plan_card::QUESTION_KEY, cx).expect("the card's field");
        crate::plan_card::expand_field("q1", crate::plan_card::QUESTION_KEY, &state, window, cx);
    })
    .expect("focused");
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        assert!(crate::plan_card::field_open("q1", crate::plan_card::QUESTION_KEY, cx).expanded, "expanded in place");
        let state = crate::plan_card::field_state("q1", crate::plan_card::QUESTION_KEY, cx).expect("the card's field");
        state.update(cx, |state, cx| state.insert("Use the launcher's token, but fall back to the authenticator when the token is older than a day.\nKeep the password path for the CI account.", window, cx));
    })
    .expect("typed");
    std::thread::sleep(std::time::Duration::from_millis(domain::decision_card::DECISION_CARD.layout.field_expand_ms + 50));
    frames(&mut cx);
    let shot = cx.capture_screenshot(window.into()).expect("a capture");
    shot.save(format!("{dir}/desktop-answer-field.png")).expect("saved");
    cx.update(|cx| {
        assert!(crate::plan_card::field_text("q1", crate::plan_card::QUESTION_KEY, cx).starts_with("Use the launcher"), "the card's draft holds it");
        let composer = inner.read(cx).composer_document().and_then(|document| document.read(cx).field_text("chat_composer", cx)).unwrap_or_default();
        assert_eq!(composer, "", "THE composer's draft is untouched");
    });
    std::mem::forget(cx);
}

/// #EXP-2071 (chat-express.json DRAW): the Chat tab's Express rows drawn
/// HEADLESS under the platform's real text system (seeded feed events,
/// no server): a block mid-stream, history (prose + 2 blocks), a failed
/// block (THE marker), presses (the resulting rows). Run with
/// `EXP_EXPRESS_SHOTS=/tmp/express cargo test -p ui -- --ignored express_pictures --nocapture`.
#[test]
#[ignore]
fn express_pictures() {
    use std::sync::Arc;
    use steer::{ActivityEvent as A, ViewerEvent as V};
    use sync::ShapeRow as _;
    let dir = std::env::var("EXP_EXPRESS_SHOTS").expect("EXP_EXPRESS_SHOTS = the output folder");
    let mut cx = gpui::HeadlessAppContext::with_platform(
        crate::test_text_system(),
        Arc::new(gpui_component_assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
        let store = Store::open(cx, None, None);
        cx.set_global(store);
        crate::queries::set_own_device_id_for_test("d1", cx);
        let collections = Store::global(cx).collections().clone();
        let root: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "r1", "team_id": "t1", "root_id": "r1", "agent_id": "ag1", "status": "idle", "shared": true,
            "title": "Release",
            "created_at": "2026-11-23T09:00:00.000Z", "updated_at": "2026-11-23T09:00:00.000Z",
        }))
        .unwrap();
        collections.sessions.update(cx, |c, cx| {
            c.seed(root.key(), root);
            cx.notify();
        });
        let agent: domain::rows::AgentDefRow = serde_json::from_value(serde_json::json!({
            "id": "ag1", "team_id": "t1", "name": "Release", "icon": "rocket", "color": "#22c55e",
        }))
        .unwrap();
        collections.agents.update(cx, |c, cx| {
            c.seed(agent.key(), agent);
            cx.notify();
        });
    });
    let tiles = "<a2ui>\nroot = Stack(children=[h, tiles])\nh = Heading(text=\"Cold start, Pixel 6a\", level=\"h3\")\ntiles = Stack(direction=\"horizontal\", children=[a, b])\na = StatTile(label=\"Before\", value=\"1.35 s\")\nb = StatTile(label=\"After\", value=\"690 ms\", delta=\"-49%\")\n</a2ui>";
    let ship = "<a2ui>\nroot = Stack(direction=\"horizontal\", children=[go, hold])\ngo = Button(label=\"Ship to beta\", on={press: Event(\"reply\", userMessage=\"Ship it to beta\")})\nhold = Button(label=\"Not yet\", on={press: Event(\"hold\")})\n</a2ui>";
    let history = format!("Cold start is down to 690 ms. Here is where it went:\n{tiles}\nThe 2.4 build is green. Ship it to beta?\n{ship}");
    let press = |name: &str, body: &str| {
        let card = domain::chat_express::ActionCard {
            kind: "action".into(),
            name: name.into(),
            context: None,
            surface_id: "e:r1:2#2".into(),
            block: Some("e:r1:2#2".into()),
            message_id: None,
        };
        domain::chat_express::action_input(&card, body)
    };
    let streaming = vec![
        V::Phase(steer::ViewerPhase::Live),
        V::Activity(1, A::user_message("Sort today's widget reports.")),
        V::Activity(2, A::turn(steer::TurnState::Started)),
        V::Activity(3, A::narration("Sorting the 14 open reports.\n<a2ui>\nroot = Stack(children=[h, p, t])\nh = Heading(text=\"Triage\", level=\"h3\")\np = Progress(value=6, max=14, label=\"Sorted\")\nt = Text(text=\"FB-8 is a duplicate of FB-3, merging it into")),
    ];
    let history_events = vec![
        V::Phase(steer::ViewerPhase::Live),
        V::Activity(1, A::user_message("How is the 2.4 build?")),
        V::Activity(2, A::narration(&history)),
    ];
    let failed = vec![
        V::Phase(steer::ViewerPhase::Live),
        V::Activity(1, A::user_message("Show me the board.")),
        V::Activity(2, A::narration("Here is the board:\n<a2ui>\nroot = Board(columns=3)\n</a2ui>\nThe open ones are FB-3, FB-8 and FB-9.")),
    ];
    let pressed = vec![
        V::Phase(steer::ViewerPhase::Live),
        V::Activity(1, A::user_message("How is the 2.4 build?")),
        V::Activity(2, A::narration(&history)),
        V::Activity(3, A::user_message(&press("reply", "Ship it to beta"))),
        V::Activity(4, A::narration("Shipping 2.4 to beta now.")),
        V::Activity(5, A::user_message(&press("hold", ""))),
    ];
    for (name, events, height) in [
        ("express-streaming", streaming, 560.),
        ("express-history", history_events, 760.),
        ("express-failed", failed, 520.),
        ("express-press", pressed, 980.),
    ] {
        if std::env::var("EXP_EXPRESS_ONLY").is_ok_and(|only| only != name) {
            continue;
        }
        let window = cx
            .open_window(gpui::size(gpui::px(1100.), gpui::px(height)), |window, cx| cx.new(|cx| SessionChatScreenView::new("r1".to_string(), window, cx)))
            .expect("a headless window");
        let view = window.root(&mut cx).expect("the view");
        cx.update_window(window.into(), |_, _, cx| {
            let inner = view.read(cx).root_view.read(cx).inner().clone();
            inner.update(cx, |inner, cx| inner.apply_events_for_test(events, cx));
        })
        .expect("events");
        for _ in 0..10 {
            cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("a frame draws");
            cx.run_until_parked();
        }
        let shot = cx.capture_screenshot(window.into()).expect("a capture");
        shot.save(format!("{dir}/{name}.png")).expect("saved");
        eprintln!("{name}");
        // Every scenario is session r1: its rows share keys with the
        // next one's (a live window would keep re-splitting them).
        cx.update_window(window.into(), |_, window, _| window.remove_window()).expect("closes");
        cx.run_until_parked();
    }
    std::mem::forget(cx);
}

// ── #EDE-65 lane O: THE composer is the chat document's footer ─────────

/// The Chat tab's live root view, its composer document and a draw.
fn chat_tab_composer(cx: &mut gpui::TestAppContext) -> (Entity<crate::steer_viewer::SteerSessionView>, Entity<eui_gpui::view::SurfaceView>, &mut gpui::VisualTestContext) {
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let inner = cx.update(|_, cx| view.read(cx).root_view.read(cx).inner().clone());
    cx.update(|_, cx| inner.update(cx, |inner, cx| inner.apply_events_for_test(vec![steer::ViewerEvent::Phase(steer::ViewerPhase::Live)], cx)));
    settle(cx);
    let document = cx.update(|_, cx| inner.read(cx).composer_document()).expect("THE composer is the chat document's footer");
    crate::steer_viewer::chat_tab_composer::DISPATCHED.with(|dispatched| dispatched.borrow_mut().clear());
    (inner, document, cx)
}

fn settle(cx: &mut gpui::VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
}

fn dispatched() -> Vec<crate::steer_viewer::chat_tab_composer::ComposerEvent> {
    crate::steer_viewer::chat_tab_composer::DISPATCHED.with(|dispatched| dispatched.borrow().clone())
}

fn type_draft(document: &Entity<eui_gpui::view::SurfaceView>, text: &str, cx: &mut gpui::VisualTestContext) {
    cx.update(|window, cx| document.update(cx, |document, cx| document.type_into("chat_composer", text, window, cx)));
    cx.run_until_parked();
    // The field's debounce, flushed (what a press or a key does first).
    cx.update(|window, cx| document.update(cx, |document, cx| document.flush_field("chat_composer", None, window, cx)));
    settle(cx);
}

/// Typing is THE draft; a send goes through the view's send (no server
/// here: refused, its draft goes back into the field).
#[gpui::test]
fn the_chat_tabs_composer_types_and_sends(cx: &mut gpui::TestAppContext) {
    use crate::steer_viewer::chat_tab_composer::ComposerEvent;
    let (inner, document, cx) = chat_tab_composer(cx);
    cx.update(|_, cx| {
        let document = document.read(cx);
        for id in ["chat_composer", "chat_plus_button"] {
            assert!(document.painted_bounds(id).is_some(), "{id} paints");
        }
    });
    type_draft(&document, "Ship it", cx);
    assert_eq!(cx.update(|_, cx| inner.read(cx).composer_draft(cx)), "Ship it", "{:?} field {:?}", dispatched(), cx.update(|_, cx| document.read(cx).field_text("chat_composer", cx)));
    cx.update(|window, cx| document.update(cx, |document, cx| document.submit_composer("chat_composer", window, cx)));
    settle(cx);
    assert!(dispatched().contains(&ComposerEvent::Send("Ship it".into())), "{:?}", dispatched());
    assert_eq!(cx.update(|_, cx| inner.read(cx).composer_draft(cx)), "Ship it", "a refused send keeps its draft");
    assert_eq!(cx.update(|_, cx| document.read(cx).field_text("chat_composer", cx)).as_deref(), Some("Ship it"), "…and the field shows it again");
}

/// A running turn makes Send the Stop (one round button), which stops it.
#[gpui::test]
fn the_chat_tabs_composer_stops_a_running_turn(cx: &mut gpui::TestAppContext) {
    use crate::steer_viewer::chat_tab_composer::ComposerEvent;
    let (inner, document, cx) = chat_tab_composer(cx);
    cx.update(|_, cx| {
        inner.update(cx, |inner, cx| inner.apply_events_for_test(
            vec![
                steer::ViewerEvent::Activity(1, steer::ActivityEvent::user_message("Ship the fix")),
                steer::ViewerEvent::Activity(2, steer::ActivityEvent::turn(steer::TurnState::Started)),
            ],
            cx,
        ))
    });
    settle(cx);
    let busy = cx.update(|_, cx| {
        let document = document.read(cx);
        document.surface().layout_node(document.index_of("chat_composer").unwrap()).and_then(|node| node.props.get("busy").cloned())
    });
    assert_eq!(busy, Some(serde_json::json!(true)), "the composer is busy while the turn runs");
    cx.update(|window, cx| document.update(cx, |document, cx| document.submit_composer("chat_composer", window, cx)));
    settle(cx);
    assert_eq!(dispatched(), vec![ComposerEvent::Stop]);
}

/// THE `/` menu above the composer: the keys move its highlight and
/// Enter picks the row (its insertion in the draft, nothing sent).
#[gpui::test]
fn the_chat_tabs_slash_menu_picks_a_row_by_key(cx: &mut gpui::TestAppContext) {
    use crate::steer_viewer::chat_tab_composer::ComposerEvent;
    let (inner, document, cx) = chat_tab_composer(cx);
    type_draft(&document, "/", cx);
    assert!(cx.update(|_, cx| document.read(cx).painted_bounds("chat_slash").is_some()), "the / menu opens over the composer");
    let items = crate::slash_commands::slash_items("/", Some(steer::activity::SessionAgent::Claude), &[]);
    let second = match &items[1] {
        crate::slash_commands::SlashItem::Command(command) => crate::slash_commands::insertion(command),
        other => panic!("{other:?}"),
    };
    for key in ["down", "enter"] {
        let taken = cx.update(|window, cx| document.update(cx, |document, cx| document.composer_key("chat_composer", key, &gpui::Modifiers::default(), false, window, cx)));
        assert!(taken, "{key} goes to the menu");
        settle(cx);
    }
    assert_eq!(dispatched().iter().filter(|e| matches!(e, ComposerEvent::Key(_))).count(), 2);
    assert_eq!(cx.update(|_, cx| inner.read(cx).composer_draft(cx)), second);
    assert_eq!(cx.update(|_, cx| document.read(cx).field_text("chat_composer", cx)), Some(second.clone()), "the insertion is in the field");
    assert!(!dispatched().iter().any(|e| matches!(e, ComposerEvent::Send(_))), "a pick never sends");
}

/// #FEED-345: the "+" Menu's Computer use switch (genUI Menu kind
/// `switch`, eui-core `menu_select`) flips and the menu STAYS open, as on
/// web, iOS and Android; the row shows the flip.
#[gpui::test]
fn the_chat_tabs_computer_use_switch_keeps_the_plus_menu_open(cx: &mut gpui::TestAppContext) {
    use sync::ShapeRow as _;
    seed_agent_chat("Hey", cx);
    cx.update(|cx| {
        let collections = Store::global(cx).collections().clone();
        let root: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "r1", "team_id": "t1", "root_id": "r1", "agent_id": "ag1", "status": "idle", "shared": true,
            "device_id": "d2", "computer_use": false,
            "created_at": "2026-11-04T09:00:00.000Z", "updated_at": "2026-11-04T09:00:00.000Z",
        }))
        .unwrap();
        collections.sessions.update(cx, |c, cx| {
            c.seed(root.key(), root);
            cx.notify();
        });
        let device: domain::rows::DeviceRow = serde_json::from_value(serde_json::json!({
            "id": "dev2", "device_id": "d2", "label": "mint", "caps": [coding::doctor::COMPUTER_USE_RUN_CAP],
            "doctor": {"checkedAt": "2026-11-04T09:00:00.000Z", "items": [{"key": "computer_use", "group": "computer_use", "state": "ok"}]},
        }))
        .unwrap();
        collections.devices.update(cx, |c, cx| {
            c.seed(sync::protocol::RowKey::Single(device.id.clone()), device);
            cx.notify();
        });
    });
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let inner = cx.update(|_, cx| view.read(cx).root_view.read(cx).inner().clone());
    cx.update(|_, cx| inner.update(cx, |inner, cx| inner.apply_events_for_test(vec![steer::ViewerEvent::Phase(steer::ViewerPhase::Live)], cx)));
    settle(cx);
    let document = cx.update(|_, cx| inner.read(cx).composer_document()).expect("THE composer");
    let switch_at = |document: &Entity<eui_gpui::view::SurfaceView>, cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            let document = document.read(cx);
            let items = document.surface().layout_node(document.index_of("chat_plus").unwrap()).and_then(|node| node.props.get("items").cloned()).unwrap_or_default();
            items.as_array().and_then(|items| items.iter().position(|item| item["value"] == "computer-use").map(|at| (at, items[at]["checked"].clone())))
        })
    };
    let (at, checked) = switch_at(&document, cx).expect("the agent's device offers Computer use: its switch row");
    assert_eq!(checked, serde_json::json!(false));
    assert!(cx.update(|window, cx| inner.update(cx, |inner, cx| inner.open_composer_plus(None, window, cx))));
    settle(cx);
    let open = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| document.read(cx).layers().iter().any(|layer| layer.owner == "chat_plus"));
    assert!(open(cx), "the + opens its Menu");
    let item = cx.update(|_, cx| document.read(cx).index_of(&format!("chat_plus.item.{at}"))).expect("the Computer use row");
    cx.update(|window, cx| document.update(cx, |document, cx| document.press(item, window, cx)));
    settle(cx);
    assert_eq!(cx.update(|_, cx| inner.read(cx).agent_computer_use(cx)).map(|(on, _)| on), Some(true), "the switch flipped the pick");
    assert_eq!(switch_at(&document, cx).map(|(_, checked)| checked), Some(serde_json::json!(true)), "the row shows the flip");
    assert!(open(cx), "the menu stays open after the switch");
}

/// The "+" Menu is THE options menu (its rows from the data); "Photo or
/// file" opens the file chooser, the pick's chip sits in the strip and
/// removes it; a pasted image stages the same way.
#[gpui::test]
fn the_chat_tabs_plus_menu_attaches_and_a_chip_unattaches(cx: &mut gpui::TestAppContext) {
    use crate::steer_viewer::chat_tab_composer::{ComposerEvent, PlusAction};
    let (inner, document, cx) = chat_tab_composer(cx);
    let items = cx.update(|_, cx| {
        let document = document.read(cx);
        document.surface().layout_node(document.index_of("chat_plus").unwrap()).and_then(|node| node.props.get("items").cloned())
    });
    assert_eq!(items.as_ref().and_then(|items| items[0]["value"].as_str()), Some("add-file"), "{items:?}");
    assert!(cx.update(|window, cx| inner.update(cx, |inner, cx| inner.open_composer_plus(None, window, cx))));
    settle(cx);
    assert!(cx.update(|_, cx| document.read(cx).layers().iter().any(|layer| layer.owner == "chat_plus")), "the + opens its Menu");
    let item = cx.update(|_, cx| document.read(cx).index_of("chat_plus.item.0")).expect("Photo or file");
    cx.update(|window, cx| document.update(cx, |document, cx| document.press(item, window, cx)));
    settle(cx);
    assert!(dispatched().contains(&ComposerEvent::Plus(PlusAction::AddFile)), "{:?}", dispatched());
    assert!(cx.did_prompt_for_paths(), "the file chooser opens");
    let dir = std::env::temp_dir().join(format!("ui-chat-tab-composer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("shot.png");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\n0000").unwrap();
    let picked = png.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![picked]));
    settle(cx);
    assert_eq!(cx.update(|_, cx| inner.read(cx).composer_files()), 1);
    let remove = cx.update(|_, cx| {
        let document = document.read(cx);
        document.placed_nodes().iter().find(|node| node.id.starts_with("chat_file") && node.id.contains("remove") && !node.id.contains("remove_tip") && !node.hidden && !node.removed).map(|node| node.id.clone())
    });
    let remove = remove.expect("the file's chip is removable");
    let index = cx.update(|_, cx| document.read(cx).index_of(&remove)).unwrap();
    cx.update(|window, cx| document.update(cx, |document, cx| document.press(index, window, cx)));
    settle(cx);
    assert!(dispatched().iter().any(|e| matches!(e, ComposerEvent::Unattach(_))), "{:?}", dispatched());
    assert_eq!(cx.update(|_, cx| inner.read(cx).composer_files()), 0, "the chip removed it");
    // A pasted image: the upload hook stages it, `attach` {files} follows.
    let pasted = eui_gpui::view::PastedImage { name: "image.png".into(), mime: "image/png".into(), path: png.clone(), size: 12 };
    cx.update(|_, cx| document.update(cx, |document, cx| document.composer_paste("chat_composer", vec![pasted], cx)));
    settle(cx);
    assert!(dispatched().contains(&ComposerEvent::Attach { pasted: true }));
    assert_eq!(cx.update(|_, cx| inner.read(cx).composer_files()), 1, "the paste staged it");
    let _ = std::fs::remove_dir_all(&dir);
}

/// #EXP-1841: the chat composer stages like the launch composer: each
/// pasted image drops `[Image #N]` at the drawn field's caret, and a
/// thumbnail's X removes its marker and renumbers the rest, the caret
/// staying where it was (composer-attachments.json `drop.caret`).
#[gpui::test]
fn the_chat_tabs_composer_drops_and_renumbers_image_markers(cx: &mut gpui::TestAppContext) {
    let (inner, document, cx) = chat_tab_composer(cx);
    type_draft(&document, "now", cx);
    // The writer's caret goes back in front of "now".
    cx.update(|window, cx| document.update(cx, |document, cx| document.insert_into_field("chat_composer", 0, "see ", window, cx)));
    settle(cx);
    let dir = std::env::temp_dir().join(format!("ui-chat-tab-markers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("shot.png");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\n0000").unwrap();
    for _ in 0..2 {
        let pasted = eui_gpui::view::PastedImage { name: "image.png".into(), mime: "image/png".into(), path: png.clone(), size: 12 };
        cx.update(|_, cx| document.update(cx, |document, cx| document.composer_paste("chat_composer", vec![pasted], cx)));
        settle(cx);
    }
    let field = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| document.read(cx).field_text("chat_composer", cx));
    let caret = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| document.read(cx).field_caret("chat_composer", cx));
    assert_eq!(field(cx).as_deref(), Some("see [Image #1] [Image #2] now"), "the markers are in the drawn field, at the caret");
    assert_eq!(caret(cx), Some(26), "the caret behind the last marker");
    assert_eq!(cx.update(|_, cx| inner.read(cx).composer_draft(cx)), "see [Image #1] [Image #2] now");
    assert_eq!(cx.update(|_, cx| inner.read(cx).composer_files()), 2);
    let remove = cx.update(|_, cx| {
        let document = document.read(cx);
        document.placed_nodes().iter().find(|node| node.id.starts_with("chat_file") && node.id.contains("remove") && !node.id.contains("remove_tip") && !node.hidden && !node.removed).map(|node| node.id.clone())
    });
    let index = cx.update(|_, cx| document.read(cx).index_of(&remove.expect("the first image's X"))).unwrap();
    cx.update(|window, cx| document.update(cx, |document, cx| document.press(index, window, cx)));
    settle(cx);
    assert_eq!(field(cx).as_deref(), Some("see [Image #1] now"), "its marker left and the rest renumbered");
    assert_eq!(caret(cx), Some(15), "the caret stays in front of \"now\", moved left by the removed marker");
    assert_eq!(cx.update(|_, cx| inner.read(cx).composer_draft(cx)), "see [Image #1] now");
    let _ = std::fs::remove_dir_all(&dir);
}

/// #EXP-2520 FOLLOW (chats.json `followCases`): a reader up in the history
/// keeps the exact scroll offset while new messages land below (no jump),
/// the rows count into THE new-messages hint, and the jump circle clears
/// it and follows again.
#[gpui::test]
fn a_new_message_while_reading_history_keeps_the_offset(cx: &mut gpui::TestAppContext) {
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let line = "A line of the agent's narration that wraps once or twice in the reading column of the chat, so rows differ.";
    let mut events = vec![steer::ViewerEvent::Phase(steer::ViewerPhase::Live)];
    for n in 0..150u64 {
        events.push(steer::ViewerEvent::Activity(2 * n + 1, steer::ActivityEvent::tool("Bash", Some(format!("step {n}")))));
        events.push(steer::ViewerEvent::Activity(2 * n + 2, steer::ActivityEvent::narration(&line.repeat(1 + (n % 3) as usize))));
    }
    apply_events(&view, events, cx);
    settle_frames(cx);
    wheel_chat(&view, 6000., cx);
    settle_frames(cx);
    assert!(!chat_follows(&view, cx), "a wheel up stops following");
    let (offset, _, _) = chat_extent(&view, cx);
    let unseen = |view: &Entity<SessionChatScreenView>, cx: &mut gpui::VisualTestContext| {
        let inner = chat_inner(view, cx);
        cx.update(|_, cx| inner.read(cx).chat_transcript().unseen())
    };
    assert_eq!(unseen(&view, cx), 0);
    apply_events(&view, vec![steer::ViewerEvent::Activity(401, steer::ActivityEvent::user_message("a new message"))], cx);
    settle_frames(cx);
    apply_events(&view, vec![steer::ViewerEvent::Activity(402, steer::ActivityEvent::narration(&line.repeat(3)))], cx);
    settle_frames(cx);
    let (now, _, _) = chat_extent(&view, cx);
    assert!((now - offset).abs() <= 0.5, "the reader's offset stays: {offset} -> {now}");
    assert!(!chat_at_bottom(&view, cx), "not pulled to the bottom");
    assert_eq!(unseen(&view, cx), 2, "both new rows light the hint");
    let inner = chat_inner(&view, cx);
    inner.update(cx, |inner, cx| {
        inner.chat_transcript_mut_for_test().scroll_to_end();
        cx.notify();
    });
    settle_frames(cx);
    assert!(chat_at_bottom(&view, cx), "the jump circle follows again: {:?}", chat_extent(&view, cx));
    assert_eq!(unseen(&view, cx), 0, "and clears the hint");
}

/// #EXP-2520 (desktop root cause): a long session, the reader 2–3 screens
/// up, then a REAL turn lands the way a chat sees it: a synced message, the
/// consumed prompt, the turn edge (the Working row), the reply streaming in
/// fragments of one message id, a tool call settling, the turn's end, the
/// synced reply and the row's own update, then a republish of the log. The
/// row at the reader's top never moves, on any frame.
#[gpui::test]
fn a_real_turn_landing_never_moves_a_reader_up_in_the_history(cx: &mut gpui::TestAppContext) {
    use sync::ShapeRow as _;
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let narration = |text: String, message: &str| steer::ActivityEvent::Narration { text, before_question_id: None, message_id: Some(message.to_string()), subagent_id: None, at: None };
    let tool = |name: &str, id: &str, detail: String| steer::ActivityEvent::Tool { name: name.to_string(), detail: Some(detail), id: Some(id.to_string()), tool_kind: None, subagent_id: None, at: None };
    let line = "The agent's narration wraps once or twice in the reading column of the chat, so rows differ in height. ";
    let mut log: Vec<steer::ActivityEvent> = Vec::new();
    for turn in 0..110usize {
        log.push(steer::ActivityEvent::user_message(format!("Prompt {turn}: please look at the crop path again.")));
        log.push(steer::ActivityEvent::turn(steer::TurnState::Started));
        log.push(narration(format!("Turn {turn} first. {}", line.repeat(1 + turn % 3)), &format!("m{turn}a")));
        for call in 0..2 {
            let id = format!("t{turn}_{call}");
            log.push(tool("Bash", &id, format!("cargo test step {turn}.{call}")));
            log.push(steer::ActivityEvent::tool_update(id, Some(steer::ToolUpdateStatus::Completed), None));
        }
        log.push(narration(format!("Turn {turn} done. {}", line.repeat(1 + (turn + 1) % 2)), &format!("m{turn}b")));
        log.push(steer::ActivityEvent::turn(steer::TurnState::Ended));
    }
    let wire: std::cell::RefCell<Vec<(u64, steer::ActivityEvent)>> = std::cell::RefCell::new(Vec::new());
    let next = |event: steer::ActivityEvent| {
        let mut wire = wire.borrow_mut();
        let seq = wire.len() as u64 + 1;
        wire.push((seq, event.clone()));
        steer::ViewerEvent::Activity(seq, event)
    };
    let mut events = vec![steer::ViewerEvent::Phase(steer::ViewerPhase::Live)];
    events.extend(log.iter().cloned().map(&next));
    apply_events(&view, events, cx);
    settle_frames(cx);
    assert!(chat_at_bottom(&view, cx), "it opens on the newest rows");
    // Two and a half screens up, as a reader's wheel goes (in steps).
    let (_, viewport, _) = chat_extent(&view, cx);
    for _ in 0..10 {
        wheel_chat(&view, viewport / 4., cx);
        one_frame(cx);
    }
    settle_frames(cx);
    assert!(!chat_follows(&view, cx), "a wheel up stops following");
    let document = chat_document(&view, cx);
    let list_top = f32::from(cx.update(|_, cx| document.read(cx).painted_bounds(crate::chat_tab_transcript::SCROLL)).expect("painted").top());
    let rows_now = |cx: &mut gpui::VisualTestContext| -> Vec<(String, f32)> {
        cx.update(|_, cx| {
            let document = document.read(cx);
            let mut rows: Vec<(String, f32)> = document
                .placed_nodes()
                .iter()
                .filter(|node| !node.removed && !node.hidden && node.id.starts_with("chat_row"))
                .filter_map(|node| Some((node.id.clone(), f32::from(document.painted_bounds(&node.id)?.top()))))
                .collect();
            rows.sort_by(|a, b| a.1.total_cmp(&b.1));
            rows
        })
    };
    let (anchor, y) = rows_now(cx).into_iter().find(|(_, top)| *top >= list_top).expect("a row on screen");
    let mut jumps: Vec<String> = Vec::new();
    let check = |step: &str, cx: &mut gpui::VisualTestContext, jumps: &mut Vec<String>| {
        let now = rows_now(cx).into_iter().find(|(id, _)| *id == anchor).map(|(_, top)| top);
        if !now.is_some_and(|now| (now - y).abs() <= 0.5) {
            let extent = chat_extent(&view, cx);
            jumps.push(format!("{step}: {anchor} {y} -> {now:?} extent {extent:?} at_bottom {}", chat_at_bottom(&view, cx)));
        }
    };
    let step = |name: &str, events: Vec<steer::ViewerEvent>, cx: &mut gpui::VisualTestContext, jumps: &mut Vec<String>| {
        apply_events(&view, events, cx);
        one_frame(cx);
        check(&format!("{name} (frame)"), cx, jumps);
        settle_frames(cx);
        check(&format!("{name} (settled)"), cx, jumps);
    };
    let seed_message = |id: &str, kind: &str, body: &str, consumed: bool, cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            let collections = Store::global(cx).collections().clone();
            let mut row = serde_json::json!({
                "id": id, "conversation_id": "c1", "session_id": "r1", "root_id": "r1", "team_id": "t1",
                "author_kind": kind, "author_id": "u2", "body": body, "created_at": "2026-11-04T11:00:00.000Z",
            });
            if consumed {
                row["consumed_at"] = serde_json::json!("2026-11-04T11:00:01.000Z");
            }
            let message: MessageRow = serde_json::from_value(row).unwrap();
            collections.messages.update(cx, |collection, cx| {
                collection.seed(message.key(), message);
                cx.notify();
            });
        });
    };
    // 1. A synced message lands (a teammate's, not consumed yet).
    seed_message("m-new", "user", "A new message while you read", false, cx);
    one_frame(cx);
    check("synced message (frame)", cx, &mut jumps);
    settle_frames(cx);
    check("synced message (settled)", cx, &mut jumps);
    // 2. The device consumes it: the prompt row and the turn edge.
    seed_message("m-new", "user", "A new message while you read", true, cx);
    step("prompt + turn", vec![next(steer::ActivityEvent::user_message("A new message while you read")), next(steer::ActivityEvent::turn(steer::TurnState::Started))], cx, &mut jumps);
    // 3. The reply streams in fragments of one message id.
    for part in 0..6 {
        step(&format!("fragment {part}"), vec![next(narration(format!("{} ", line), "m-live"))], cx, &mut jumps);
    }
    // 4. A tool call, then its settle.
    step("tool", vec![next(tool("Bash", "t-live", "cargo test".into()))], cx, &mut jumps);
    step("tool settle", vec![next(steer::ActivityEvent::tool_update("t-live", Some(steer::ToolUpdateStatus::Completed), None))], cx, &mut jumps);
    step("second reply", vec![next(narration(format!("Done. {line}"), "m-live2"))], cx, &mut jumps);
    // 5. The turn ends.
    step("turn end", vec![next(steer::ActivityEvent::turn(steer::TurnState::Ended))], cx, &mut jumps);
    // 6. The synced reply and the row's own update.
    seed_message("m-reply", "agent", &format!("Done. {line}"), false, cx);
    cx.update(|_, cx| {
        let collections = Store::global(cx).collections().clone();
        let root: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "r1", "team_id": "t1", "root_id": "r1", "agent_id": "ag1", "status": "idle", "shared": true,
            "last_turn_at": "2026-11-04T11:00:05.000Z",
            "created_at": "2026-11-04T09:00:00.000Z", "updated_at": "2026-11-04T11:00:05.000Z",
        }))
        .unwrap();
        collections.sessions.update(cx, |collection, cx| {
            collection.seed(root.key(), root);
            cx.notify();
        });
    });
    one_frame(cx);
    check("synced reply + row (frame)", cx, &mut jumps);
    settle_frames(cx);
    check("synced reply + row (settled)", cx, &mut jumps);
    // 7. A republish of the whole log (the same rows).
    let mut replay = vec![steer::ViewerEvent::Reset];
    replay.extend(wire.borrow().iter().cloned().map(|(seq, event)| steer::ViewerEvent::Activity(seq, event)));
    replay.push(steer::ViewerEvent::Synced { first_seq: 1, truncated: false });
    step("republish", replay, cx, &mut jumps);
    assert!(jumps.is_empty(), "the reader's row moved:\n{}", jumps.join("\n"));
}

/// #EXP-2520 (desktop root cause): a chat's engine is released after a
/// quiet spell (`IDLE_RELEASE`) and a NEW MESSAGE brings it back; the view
/// follows the new engine (#EXP-1383), whose backlog is the same history
/// and then the new turn. It used to start a fresh feed and jump to the
/// newest row; a reader up in the history now stays on their row (the
/// backlog swaps in as one change) and the new rows light the hint. A
/// reader on the tail still lands on the newest row.
#[gpui::test]
fn a_new_message_waking_a_released_chat_keeps_the_reader_in_the_history(cx: &mut gpui::TestAppContext) {
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let line = "The agent's narration wraps once or twice in the reading column of the chat, so rows differ in height. ";
    let mut log: Vec<steer::ActivityEvent> = Vec::new();
    for turn in 0..90usize {
        log.push(steer::ActivityEvent::user_message(format!("Prompt {turn}: please look at the crop path again.")));
        log.push(steer::ActivityEvent::tool("Bash", Some(format!("cargo test step {turn}"))));
        log.push(steer::ActivityEvent::narration(format!("Turn {turn}. {}", line.repeat(1 + turn % 3))));
    }
    let mut events = vec![steer::ViewerEvent::Phase(steer::ViewerPhase::Live)];
    let mut seq = 0u64;
    for event in log.iter().cloned() {
        seq += 1;
        events.push(steer::ViewerEvent::Activity(seq, event));
    }
    apply_events(&view, events, cx);
    settle_frames(cx);
    let (_, viewport, _) = chat_extent(&view, cx);
    for _ in 0..10 {
        wheel_chat(&view, viewport / 4., cx);
        one_frame(cx);
    }
    settle_frames(cx);
    assert!(!chat_follows(&view, cx), "a wheel up stops following");
    let document = chat_document(&view, cx);
    let list_top = f32::from(cx.update(|_, cx| document.read(cx).painted_bounds(crate::chat_tab_transcript::SCROLL)).expect("painted").top());
    let rows_now = |cx: &mut gpui::VisualTestContext| -> Vec<(String, f32)> {
        cx.update(|_, cx| {
            let document = document.read(cx);
            let mut rows: Vec<(String, f32)> = document
                .placed_nodes()
                .iter()
                .filter(|node| !node.removed && !node.hidden && node.id.starts_with("chat_row"))
                .filter_map(|node| Some((node.id.clone(), f32::from(document.painted_bounds(&node.id)?.top()))))
                .collect();
            rows.sort_by(|a, b| a.1.total_cmp(&b.1));
            rows
        })
    };
    let (anchor, y) = rows_now(cx).into_iter().find(|(_, top)| *top >= list_top).expect("a row on screen");
    let held = |cx: &mut gpui::VisualTestContext| rows_now(cx).into_iter().find(|(id, _)| *id == anchor).map(|(_, top)| top);
    // A new message wakes the released chat: the new engine's backlog.
    let mut backlog = log.clone();
    backlog.push(steer::ActivityEvent::user_message("A new message while you read"));
    backlog.push(steer::ActivityEvent::turn(steer::TurnState::Started));
    backlog.push(steer::ActivityEvent::narration(format!("On it. {line}")));
    let inner = chat_inner(&view, cx);
    inner.update(cx, |inner, cx| inner.follow_engine_for_test(backlog, cx));
    for frame in 0..3 {
        one_frame(cx);
        let now = held(cx);
        assert!(now.is_some_and(|now| (now - y).abs() <= 0.5), "frame {frame}: the reader stays on their row: {y} -> {now:?}");
    }
    // The backlog went quiet (`REPLAY_QUIET` reads the wall clock): it
    // swaps in on the staging's next tick.
    std::thread::sleep(steer::REPLAY_QUIET + std::time::Duration::from_millis(100));
    for _ in 0..3 {
        cx.executor().advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
    }
    settle_frames(cx);
    let now = held(cx);
    assert!(now.is_some_and(|now| (now - y).abs() <= 0.5), "after the swap the reader stays on their row: {y} -> {now:?}");
    assert!(!chat_at_bottom(&view, cx), "not pulled to the bottom: {:?}", chat_extent(&view, cx));
    let state = cx.update(|_, cx| inner.read(cx).feed_state_for_test());
    assert_eq!(state, (false, log.len() + 2), "the backlog swapped in (the turn edge is a slot)");
    assert!(cx.update(|_, cx| inner.read(cx).chat_transcript().unseen()) > 0, "the new rows light the hint");
    // On the tail, a followed engine opens on its newest row as before.
    inner.update(cx, |inner, cx| {
        inner.chat_transcript_mut_for_test().scroll_to_end();
        cx.notify();
    });
    settle_frames(cx);
    assert!(painted_markdowns(&document, cx).iter().any(|(_, text, _)| text.starts_with("On it.")), "the new engine's rows swapped in");
    let mut again = log.clone();
    again.push(steer::ActivityEvent::narration(format!("Back again. {line}")));
    inner.update(cx, |inner, cx| inner.follow_engine_for_test(again, cx));
    settle_frames(cx);
    assert!(chat_at_bottom(&view, cx), "a reader on the tail follows: {:?}", chat_extent(&view, cx));
}

/// #EXP-2520: the synthetic rows after the feed (the synced tail, the
/// trailing cards, the own bubbles) are keyed by their own ids, never by
/// position. A not-live chat shows its newest `SYNCED_TAIL_MAX` synced
/// messages; one more lands and the oldest of them leaves: every later
/// row's position shifts by one. The reader up in that tail stays on THEIR
/// row (a positional key would name the next row, and the view jumped).
#[gpui::test]
fn a_synced_tail_row_leaving_never_moves_a_reader_up_in_the_tail(cx: &mut gpui::TestAppContext) {
    use sync::ShapeRow as _;
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    let line = "The agent's narration wraps once or twice in the reading column of the chat, so rows differ in height. ";
    let feed_at = domain::session_tree::iso_ms("2026-11-04T09:30:00.000Z");
    let narration = |text: String| steer::ActivityEvent::Narration { text, before_question_id: None, message_id: None, subagent_id: None, at: feed_at };
    // The device's feed (not live): older than every synced message.
    let events: Vec<steer::ViewerEvent> = (0..20u64).map(|n| steer::ViewerEvent::Activity(n + 1, narration(format!("Feed {n}. {}", line.repeat(1 + n as usize % 2))))).collect();
    apply_events(&view, events, cx);
    let seed_synced = |n: usize, cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            let collections = Store::global(cx).collections().clone();
            let message: MessageRow = serde_json::from_value(serde_json::json!({
                "id": format!("s{n:02}"), "conversation_id": "c1", "session_id": "r1", "root_id": "r1", "team_id": "t1",
                "author_kind": "agent", "body": format!("Synced {n}. {}", line.repeat(1 + n % 3)),
                "created_at": format!("2026-11-04T10:{n:02}:00.000Z"),
            }))
            .unwrap();
            collections.messages.update(cx, |collection, cx| {
                collection.seed(message.key(), message);
                cx.notify();
            });
        });
    };
    // "Hey" and fifty more: the tail holds the newest fifty (never "Hey").
    for n in 1..=steer::enet_steer::SYNCED_TAIL_MAX {
        seed_synced(n, cx);
    }
    settle_frames(cx);
    let document = chat_document(&view, cx);
    let synced_rows = |cx: &mut gpui::VisualTestContext| painted_markdowns(&document, cx).into_iter().filter(|(_, text, _)| text.starts_with("Synced ")).count();
    assert!(synced_rows(cx) > 0, "the synced tail draws");
    assert!(chat_at_bottom(&view, cx), "it opens on the newest rows");
    let (_, viewport, _) = chat_extent(&view, cx);
    for _ in 0..6 {
        wheel_chat(&view, viewport / 4., cx);
        one_frame(cx);
    }
    settle_frames(cx);
    assert!(!chat_follows(&view, cx), "a wheel up stops following");
    let list_top = f32::from(cx.update(|_, cx| document.read(cx).painted_bounds(crate::chat_tab_transcript::SCROLL)).expect("painted").top());
    let (y, text, _) = painted_markdowns(&document, cx)
        .into_iter()
        .find(|(y, text, _)| *y >= list_top && text.starts_with("Synced "))
        .expect("a synced row at the reader's top");
    let held = |cx: &mut gpui::VisualTestContext| painted_markdowns(&document, cx).into_iter().find(|(_, t, _)| *t == text).map(|(y, _, _)| y);
    // One more lands: the oldest leaves the tail, every later position shifts.
    seed_synced(steer::enet_steer::SYNCED_TAIL_MAX + 1, cx);
    one_frame(cx);
    let now = held(cx);
    assert!(now.is_some_and(|now| (now - y).abs() <= 0.5), "the frame it lands: {text:?} {y} -> {now:?}");
    settle_frames(cx);
    let now = held(cx);
    assert!(now.is_some_and(|now| (now - y).abs() <= 0.5), "settled: {text:?} {y} -> {now:?}");
    assert!(!chat_at_bottom(&view, cx), "not pulled to the bottom");
}

// ---------------------------------------------------------------------------
// #EXP-2630: a running Workflow's live card, tick by tick
// ---------------------------------------------------------------------------

/// The live workflow at progress step `k`: four phases, the lanes of each
/// starting and finishing a few per step, the last phase one lane;
/// `announced` = a started phase lists every lane at once (queued ones
/// too), as a workflow that declares its agents up front.
fn workflow_of(k: usize, announced: bool) -> steer::WorkflowState {
    use steer::{WorkflowAgent, WorkflowAgentState, WorkflowPhase, WorkflowStatus};
    let phases = [("Explore", 6usize), ("Audit", 8), ("Verify", 10), ("Synthesize", 1)];
    let mut agents = Vec::new();
    let mut index = 0u32;
    for (p, (_, lanes)) in phases.iter().enumerate() {
        let first = index as usize + 1;
        let phase_started = k >= (first * 2) / 3;
        for lane in 0..*lanes {
            index += 1;
            // Agent `index` starts at step 2·index/3 and runs 3 steps.
            let start = (index as usize * 2) / 3;
            let state = if k < start {
                WorkflowAgentState::Queued
            } else if k < start + 3 {
                WorkflowAgentState::Running
            } else {
                WorkflowAgentState::Done
            };
            if state == WorkflowAgentState::Queued && lane > 0 && !(announced && phase_started) {
                continue;
            }
            agents.push(WorkflowAgent {
                index,
                label: format!("{}-{lane}", phases[p].0.to_lowercase()),
                phase_index: Some(p as u32 + 1),
                agent_id: Some(format!("a{index}")),
                model: Some("sonnet".into()),
                state,
                duration_ms: (state == WorkflowAgentState::Done).then_some(61_000 + index as u64 * 7_000),
                ..WorkflowAgent::default()
            });
        }
    }
    steer::WorkflowState {
        id: "wf1".into(),
        name: "dependency-review".into(),
        status: WorkflowStatus::Running,
        phases: phases.iter().enumerate().map(|(p, (title, _))| WorkflowPhase { index: p as u32 + 1, title: title.to_string() }).collect(),
        agents,
        ..steer::WorkflowState::default()
    }
}

/// Every painted host row and bubble text of the document: id → top (px).
fn painted_tops(document: &Entity<eui_gpui::view::SurfaceView>, cx: &mut gpui::VisualTestContext) -> std::collections::HashMap<String, (f32, f32)> {
    cx.update(|_, cx| {
        let document = document.read(cx);
        document
            .placed_nodes()
            .iter()
            .filter(|node| !node.hidden && !node.removed && (node.id.starts_with("chat_row_host.") || node.component == "Markdown"))
            .filter_map(|node| {
                let bounds = document.painted_bounds(&node.id)?;
                Some((node.id.clone(), (f32::from(bounds.origin.y), f32::from(bounds.size.height))))
            })
            .collect()
    })
}

/// One tick's count: frames drawn until nothing asked for another, the
/// rows above the card that moved on screen (per frame, summed), the
/// largest move, the card's height change, and the frames whose list
/// offset jumped.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct TickCount {
    frames: usize,
    shifts: usize,
    max_shift: f32,
    card_dh: f32,
    misfits: usize,
    /// Bubble bodies the tick prepared (a whole push of the document).
    bodies: usize,
}

struct WorkflowRig<'a> {
    view: Entity<SessionChatScreenView>,
    cx: &'a mut gpui::VisualTestContext,
    seq: u64,
    announced: bool,
    notified: std::rc::Rc<std::cell::Cell<usize>>,
    _watch: Vec<gpui::Subscription>,
}

impl WorkflowRig<'_> {
    fn card_id(&mut self) -> String {
        let inner = chat_inner(&self.view, self.cx);
        let id = self.cx.update(|_, cx| {
            inner.read(cx).feed_for_test().items().iter().find(|item| matches!(&item.kind, steer::FeedKind::Tool { call_id: Some(id), .. } if id == "wf1")).map(|item| item.id)
        });
        crate::chat_tab_transcript::host_id(&crate::chat_tab_transcript::row_key(id.expect("the Workflow row")))
    }

    /// One progress tick: the clock a second on, the workflow at step `k`
    /// (`None` = the timer alone), then frames until none asks for one.
    fn tick(&mut self, k: Option<usize>) -> TickCount {
        let document = chat_document(&self.view, self.cx);
        let card = self.card_id();
        let mut before = painted_tops(&document, self.cx);
        let inner = chat_inner(&self.view, self.cx);
        let misfits_before = self.cx.update(|_, cx| inner.read(cx).chat_transcript().misfits().len());
        crate::chat_tab_transcript::counters::reset();
        if let Some(k) = k {
            self.seq += 1;
            apply_events(&self.view, vec![steer::ViewerEvent::Activity(self.seq, steer::ActivityEvent::workflow(workflow_of(k, self.announced)))], self.cx);
        }
        self.cx.executor().advance_clock(std::time::Duration::from_millis(1000));
        let mut count = TickCount::default();
        let card_h0 = before.get(&card).map(|(_, h)| *h);
        for _ in 0..8 {
            let asked = self.notified.get();
            one_frame(self.cx);
            count.frames += 1;
            let now = painted_tops(&document, self.cx);
            let card_y = now.get(&card).map(|(y, _)| *y).unwrap_or(f32::MAX);
            for (id, (y, _)) in &now {
                if *id == card || *y >= card_y {
                    continue;
                }
                if let Some((was, _)) = before.get(id) {
                    let dy = (y - was).abs();
                    if dy > 0.5 {
                        count.shifts += 1;
                        count.max_shift = count.max_shift.max(dy);
                    }
                }
            }
            before = now;
            self.cx.run_until_parked();
            if self.notified.get() == asked {
                break;
            }
        }
        count.card_dh = before.get(&card).map(|(_, h)| *h).zip(card_h0).map_or(0., |(h, h0)| h - h0);
        count.misfits = self.cx.update(|_, cx| inner.read(cx).chat_transcript().misfits().len()) - misfits_before;
        count.bodies = crate::chat_tab_transcript::counters::take().2;
        count
    }
}

/// A chat whose agent runs a Workflow under 40 rows of history, settled.
fn workflow_rig(announced: bool, cx: &mut gpui::TestAppContext) -> WorkflowRig<'_> {
    seed_agent_chat("Hey", cx);
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    cx.simulate_resize(gpui::size(gpui::px(1440.), gpui::px(900.)));
    let line = "A line of the agent's narration that wraps once or twice in the reading column of the chat, so rows differ.";
    let mut events = vec![steer::ViewerEvent::Phase(steer::ViewerPhase::Live)];
    let mut seq = 0u64;
    let mut push = |event, events: &mut Vec<steer::ViewerEvent>| {
        seq += 1;
        events.push(steer::ViewerEvent::Activity(seq, event));
    };
    for n in 0..20u64 {
        push(steer::ActivityEvent::tool("Bash", Some(format!("step {n}"))), &mut events);
        push(steer::ActivityEvent::narration(&line.repeat(1 + (n % 3) as usize)), &mut events);
    }
    let started = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64 - 21 * 60_000;
    push(steer::ActivityEvent::turn_at(steer::TurnState::Started, Some(started), Some(12_000)), &mut events);
    push(steer::ActivityEvent::Tool { name: "Workflow".into(), detail: Some("dependency-review".into()), id: Some("wf1".into()), tool_kind: None, subagent_id: None, at: Some(started) }, &mut events);
    push(steer::ActivityEvent::workflow(workflow_of(0, announced)), &mut events);
    apply_events(&view, events, cx);
    let document = chat_document(&view, cx);
    cx.update(|_, cx| document.update(cx, |document, _| document.record_bounds(true)));
    settle_frames(cx);
    let notified = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let inner = chat_inner(&view, cx);
    let watch = cx.update(|_, cx| {
        let (a, b) = (notified.clone(), notified.clone());
        vec![cx.observe(&inner, move |_, _| a.set(a.get() + 1)), cx.observe(&document, move |_, _| b.set(b.get() + 1))]
    });
    WorkflowRig { view, cx, seq, announced, notified, _watch: watch }
}

/// #EXP-2630 probe: per tick, at the bottom and scrolled up.
#[gpui::test]
#[ignore = "a probe: --ignored --nocapture"]
fn workflow_tick_probe(cx: &mut gpui::TestAppContext) {
    let mut rig = workflow_rig(std::env::var("EXP_2630_ANNOUNCED").is_ok(), cx);
    for (label, scrolled) in [("bottom", false), ("reading", true)] {
        if scrolled {
            wheel_chat(&rig.view, 300., rig.cx);
            settle_frames(rig.cx);
        }
        let mut all = Vec::new();
        for k in 1..=20 {
            let count = rig.tick((k % 3 != 0).then_some(k));
            println!("[2630] {label} tick {k:2}: {count:?}");
            all.push(count);
        }
        let n = all.len() as f32;
        println!(
            "[2630] {label}: frames/tick {:.2} · shifts/tick {:.2} · max shift {:.1} px · card height changes {} · misfits {}",
            all.iter().map(|c| c.frames).sum::<usize>() as f32 / n,
            all.iter().map(|c| c.shifts).sum::<usize>() as f32 / n,
            all.iter().map(|c| c.max_shift).fold(0., f32::max),
            all.iter().filter(|c| c.card_dh.abs() > 0.5).count(),
            all.iter().map(|c| c.misfits).sum::<usize>(),
        );
    }
}

/// #EXP-2630 (work-card.json RESERVE, LANE CAP): while a workflow runs,
/// one progress tick (or the timer alone) draws ONE frame, paints every
/// row at its measured height, never shrinks the card, and moves the rows
/// above it only when the card grew (a lane arrived): a following reader
/// at the bottom sees no jump when lanes finish or a phase folds (before:
/// the whole chat slid by up to 372 px on every fold).
#[gpui::test]
fn a_running_workflow_card_moves_no_row_above_it_per_tick(cx: &mut gpui::TestAppContext) {
    let mut rig = workflow_rig(false, cx);
    let mut grew = 0;
    for k in 1..=20 {
        let count = rig.tick((k % 3 != 0).then_some(k));
        assert!(count.frames <= 1, "tick {k}: {count:?}");
        assert_eq!(count.misfits, 0, "tick {k}: {count:?}");
        assert!(count.card_dh >= -0.5, "tick {k}: the card shrank mid-run: {count:?}");
        // #EXP-2630: the card's (and the working row's) progress lays out
        // those rows alone: no whole push (every bubble's prose prepared).
        assert_eq!(count.bodies, 0, "tick {k}: a progress event pushed the whole document: {count:?}");
        if count.card_dh > 0.5 {
            grew += 1;
        } else {
            assert_eq!(count.shifts, 0, "tick {k}: rows above the card moved: {count:?}");
        }
    }
    assert!(grew > 0, "lanes arrived during the run");
    // Scrolled up reading: nothing above the card moves, ever.
    wheel_chat(&rig.view, 300., rig.cx);
    settle_frames(rig.cx);
    for k in 21..=30 {
        let count = rig.tick(Some(k));
        assert_eq!(count.shifts, 0, "tick {k} while reading: {count:?}");
    }
}

/// #EXP-2630: the card mid-run under the platform's real text system:
/// main-thread ms per progress tick (the event and its frame), the spans
/// it ran, and (`EXP_CHAT_SHOTS`) the pictures.
#[test]
#[ignore = "a probe: --ignored --nocapture"]
fn workflow_tick_headless() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use sync::ShapeRow as _;
    let (spans, _guard) = crate::span_clock::SpanClock::install();
    // `EXP_LAG_STRESS`: busy threads beside the bench (lag-stress.sh).
    println!("[2630] stress: {} busy threads", crate::lag_bench::stress());
    let history: u64 = std::env::var("EXP_2630_HISTORY").ok().and_then(|n| n.parse().ok()).unwrap_or(20);
    let mut cx = gpui::HeadlessAppContext::with_platform(crate::test_text_system(), Arc::new(gpui_component_assets::Assets), gpui_platform::current_headless_renderer);
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
        let store = Store::open(cx, None, None);
        cx.set_global(store);
        crate::queries::set_own_device_id_for_test("d1", cx);
        let collections = Store::global(cx).collections().clone();
        let root: SessionRow = serde_json::from_value(serde_json::json!({
            "id": "r1", "team_id": "t1", "root_id": "r1", "agent_id": "ag1", "status": "running", "busy": true, "shared": true, "title": "Dependency review",
            "created_at": "2026-11-04T09:00:00.000Z", "updated_at": "2026-11-04T09:00:00.000Z",
        }))
        .unwrap();
        collections.sessions.update(cx, |c, cx| {
            c.seed(root.key(), root);
            cx.notify();
        });
    });
    let announced = std::env::var("EXP_2630_ANNOUNCED").is_ok();
    let window = cx
        .open_window(gpui::size(gpui::px(1100.), gpui::px(900.)), |window, cx| cx.new(|cx| SessionChatScreenView::new("r1".to_string(), window, cx)))
        .expect("a headless window");
    let view = window.root(&mut cx).expect("the view");
    let handle: gpui::AnyWindowHandle = window.into();
    let frame = |cx: &mut gpui::HeadlessAppContext| {
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
        cx.run_until_parked();
    };
    let apply = |events: Vec<steer::ViewerEvent>, cx: &mut gpui::HeadlessAppContext| {
        cx.update_window(handle, |_, _, cx| {
            let inner = view.read(cx).root_view.read(cx).inner().clone();
            inner.update(cx, |inner, cx| inner.apply_events_for_test(events, cx));
        })
        .unwrap();
    };
    let line = "A line of the agent's narration that wraps once or twice in the reading column of the chat, so rows differ.";
    let mut events = vec![steer::ViewerEvent::Phase(steer::ViewerPhase::Live)];
    let mut seq = 0u64;
    let mut push = |event, events: &mut Vec<steer::ViewerEvent>| {
        seq += 1;
        events.push(steer::ViewerEvent::Activity(seq, event));
    };
    push(steer::ActivityEvent::user_message("Review the npm dependencies for security issues."), &mut events);
    for n in 0..history {
        push(steer::ActivityEvent::tool("Bash", Some(format!("npm ls --depth {n}"))), &mut events);
        push(steer::ActivityEvent::narration(&line.repeat(1 + (n % 3) as usize)), &mut events);
    }
    let started = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64 - 21 * 60_000;
    push(steer::ActivityEvent::turn_at(steer::TurnState::Started, Some(started), Some(12_000)), &mut events);
    push(steer::ActivityEvent::Tool { name: "Workflow".into(), detail: Some("dependency-review".into()), id: Some("wf1".into()), tool_kind: None, subagent_id: None, at: Some(started) }, &mut events);
    push(steer::ActivityEvent::workflow(workflow_of(0, announced)), &mut events);
    apply(events, &mut cx);
    for _ in 0..8 {
        frame(&mut cx);
        cx.advance_clock(Duration::from_millis(50));
    }
    spans.reset();
    let shots = std::env::var("EXP_CHAT_SHOTS").ok();
    let mut ms = Vec::new();
    let ticks: usize = std::env::var("EXP_2630_TICKS").ok().and_then(|n| n.parse().ok()).unwrap_or(24);
    for k in 1..=ticks {
        let t = Instant::now();
        if k % 3 != 0 {
            seq += 1;
            apply(vec![steer::ViewerEvent::Activity(seq, steer::ActivityEvent::workflow(workflow_of(k, announced)))], &mut cx);
        }
        cx.advance_clock(Duration::from_millis(1000));
        frame(&mut cx);
        ms.push(t.elapsed().as_secs_f64() * 1e3);
        if let (Some(dir), true) = (&shots, k == 8 || k == 20) {
            cx.capture_screenshot(handle).expect("the frame").save(std::path::Path::new(dir).join(format!("workflow-card-{k}.png"))).expect("the PNG");
        }
    }
    let mut sorted = ms.clone();
    sorted.sort_by(f64::total_cmp);
    println!("[2630] headless tick (event + frame): p50 {:.2} ms · p95 {:.2} ms · max {:.2} ms", sorted[sorted.len() / 2], sorted[(sorted.len() * 95) / 100], sorted[sorted.len() - 1]);
    crate::lag_bench::summary("workflow tick (event + frame)", &ms);
    println!("[2630] spans per {ticks} ticks: {}", spans.watched(&["steer.", "chat.", "render(", "eui."]));
    std::mem::forget(cx);
}

/// #EXP-2157: a chat that stops being readable while its tab is open (its
/// row leaves the synced sessions: unshared, moved to another team) drops
/// its transcript and says "Chat not found", like web and Android; never
/// a kept transcript or "The agent is starting".
#[gpui::test]
fn a_chat_that_leaves_the_sessions_shape_says_chat_not_found(cx: &mut gpui::TestAppContext) {
    use sync::ShapeRow as _;
    seed_agent_chat("Hey", cx);
    cx.update(|cx| {
        let sessions = Store::global(cx).collections().sessions.clone();
        sessions.update(cx, |collection, cx| {
            collection.set_phase_for_test(sync::ShapeSyncPhase::Live);
            cx.notify();
        });
    });
    let (view, cx) = cx.add_window_view(|window, cx| SessionChatScreenView::new("r1".to_string(), window, cx));
    for _ in 0..3 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    cx.update(|_, cx| assert!(view.read(cx).model.is_some(), "the readable chat shows its transcript"));
    cx.update(|_, cx| {
        let sessions = Store::global(cx).collections().sessions.clone();
        sessions.update(cx, |collection, cx| {
            let key = collection.get("r1").expect("the root").key();
            collection.remove_for_test(&key);
            cx.notify();
        });
    });
    for _ in 0..3 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    cx.update(|_, cx| assert!(view.read(cx).model.is_none(), "the gone chat's transcript goes with its row"));
    // Past the grace: the page says so.
    view.update(cx, |view, _| view.opened_at -= MISSING_GRACE);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|_, cx| {
        let ready = Store::global(cx).collections().sessions.read(cx).is_ready();
        assert!(chat_not_found(ready, view.read(cx).model.is_some(), view.read(cx).opened_at.elapsed()));
    });
}
