//! `plan-page` (Special components): #EXP-1662 THE plan tab
//! (`fixtures/plan-page.json` ×4), the IDE half of the entry the web page
//! draws (`PlanPageSpecimen`). It paints `specimen` WIDE at 1280 × 720 with the
//! REAL parts: the chat's title (`specimen.chatName`) + THE Segmented of the
//! session screen (#EXP-1732, [`crate::session_chat::screen_tabs`]; the plan
//! is an opened item now, its `‹` back over it) over the REAL body
//! ([`crate::plan_page::plan_page`]): THE Outline with `specimen.activeSection`
//! active, the document from its top (pictures = the committed samples,
//! EXP-1654: [`crate::specimen_pictures`] seeds the entry's cache) and the
//! questions RAIL on question 1 (#FEED-191).
//! `EXP_DEV_SCREEN=specimen:plan-page` draws it full-window.

use domain::plan_page::PLAN_PAGE;
use domain::rows::MessageRow;
use domain::session_tree::SessionChatRow;
use gpui::{div, px, App, Div, ParentElement as _, Styled as _, Window};
use gpui_component::v_flex;

use crate::markdown::ImageCache;
use crate::plan_page::PlanPageState;
use crate::session_chat::ChatText;

pub(crate) const ID: &str = "plan-page";
pub(crate) const OWNER: &str = "EXP-1493";

/// The specimen's message id and session (web `plan-page-specimen.tsx`).
const MESSAGE_ID: &str = "plan-specimen";
const SESSION_ID: &str = "plan-specimen-session";

/// The specimen's size (`specimen.$comment`: wide = 1280 × 720).
const WIDE: (f32, f32) = (1280., 720.);

/// The specimen card as its chat row.
pub(crate) fn row() -> SessionChatRow {
    let message = MessageRow {
        id: MESSAGE_ID.to_string(),
        conversation_id: "plan-specimen-conversation".to_string(),
        session_id: SESSION_ID.to_string(),
        author_kind: Some("agent".to_string()),
        author_session_id: Some(SESSION_ID.to_string()),
        card: Some(PLAN_PAGE.specimen.card.clone()),
        ..Default::default()
    };
    domain::session_tree::ask_card_row(&message).expect("the specimen is a plan card")
}

pub(crate) fn render(window: &mut Window, cx: &mut App) -> Div {
    let images = window
        .use_keyed_state("sg-plan-page-images", cx, |_, _| {
            let mut cache = ImageCache::new(None);
            crate::specimen_pictures::seed_attachments(&mut cache);
            cache
        })
        .clone();
    let state = window.use_keyed_state("sg-plan-page-state", cx, |_, _| PlanPageState::default()).read(cx).clone();
    let row = row();
    // #EXP-2295: the plan is its own pushed page: ‹ + its title replace the
    // chat's header and tabs.
    let header = crate::session_chat::item_header(&PLAN_PAGE.copy.title, None, std::rc::Rc::new(|_, _| {}), cx);
    let page = crate::plan_page::plan_page(
        crate::plan_page::PlanPageProps {
            row: &row,
            text: &ChatText::default(),
            images: &images,
            state: &state,
            answer: true,
        },
        window,
        cx,
    );
    v_flex()
        // At most the specimen's width: a narrower pane (the IDE window
        // beside its sidebar) shrinks it, never clips the header and rail.
        .w_full()
        .max_w(px(WIDE.0))
        .h(px(WIDE.1))
        .overflow_hidden()
        .rounded(px(24.))
        .border_1()
        .border_color(theme::tokens::glass::STROKE_CARD.to_hsla())
        .bg(crate::dock::card_fill())
        .child(header)
        .child(div().flex_1().min_h_0().w_full().child(page))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The specimen = a waiting plan with two questions and four resolved
    /// pictures (one group: THE Mosaic with "+1").
    #[test]
    fn the_plan_page_specimen_is_the_fixture_card() {
        let SessionChatRow::Plan { questions, decision: None, plan, .. } = row() else {
            panic!("a waiting plan");
        };
        assert_eq!(questions.len(), 2);
        let outline = domain::plan_page::plan_outline(&plan);
        assert!(outline.iter().any(|section| section.id == PLAN_PAGE.specimen.active_section));
    }

    /// #EXP-2327 pictures: a plan whose card carries its own `title` beside
    /// sectioned pages heads its page with that title (web `decisionTitle`),
    /// the first page's title staying the step heading. Run with
    /// `EXP_PLAN_SHOTS=/tmp/plan cargo test -p ui -- --ignored
    /// plan_page_title_pictures --nocapture`.
    #[test]
    #[ignore]
    fn plan_page_title_pictures() {
        use gpui::{AppContext as _, Entity, IntoElement, Render};

        let dir = std::env::var("EXP_PLAN_SHOTS").expect("EXP_PLAN_SHOTS = the output folder");
        fn titled() -> SessionChatRow {
            let message = MessageRow {
                id: "plan-title".to_string(),
                conversation_id: "plan-title-conversation".to_string(),
                session_id: SESSION_ID.to_string(),
                author_kind: Some("agent".to_string()),
                author_session_id: Some(SESSION_ID.to_string()),
                card: Some(serde_json::json!({
                    "kind": "plan",
                    "title": "Team scope picker",
                    "pages": [
                        { "title": "Composer menu", "text": "The composer's + menu gains a Teams row: the chat's team, a press switches it.", "pictures": [], "question": null },
                        { "title": "Settings", "text": "Settings → General names the default team for new chats.", "pictures": [], "question": null },
                    ],
                    "decision": null,
                })),
                ..Default::default()
            };
            domain::session_tree::ask_card_row(&message).expect("a plan card")
        }
        struct Host {
            images: Entity<ImageCache>,
        }
        impl Render for Host {
            fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                let row = titled();
                let state = PlanPageState::default();
                let header = crate::session_chat::item_header(&PLAN_PAGE.copy.title, None, std::rc::Rc::new(|_, _| {}), cx);
                let page = crate::plan_page::plan_page(
                    crate::plan_page::PlanPageProps { row: &row, text: &ChatText::default(), images: &self.images, state: &state, answer: true },
                    window,
                    cx,
                );
                v_flex()
                    .size_full()
                    .bg(crate::dock::card_fill())
                    .child(header)
                    .child(div().flex_1().min_h_0().w_full().child(page))
            }
        }
        let mut cx = gpui::HeadlessAppContext::with_platform(crate::test_text_system(), std::sync::Arc::new(crate::shell_bench::Assets), gpui_platform::current_headless_renderer);
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let window = cx
            .open_window(gpui::size(px(WIDE.0), px(WIDE.1)), |_, cx| cx.new(|cx| Host { images: cx.new(|_| ImageCache::new(None)) }))
            .expect("a headless window");
        for _ in 0..4 {
            cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("a frame draws");
            cx.run_until_parked();
        }
        cx.capture_screenshot(window.into()).expect("a capture").save(format!("{dir}/desktop-plan-page-title.png")).expect("saved");
        std::mem::forget(cx);
    }

    /// #EXP-2771 WIDE pictures: THE plan page in a wide pane (2560 × 1400)
    /// on a page of two portrait phone pictures side by side (THE Mosaic's
    /// halves) and a page of four landscape ones over a lone portrait: the
    /// column as wide as the chat's, every picture whole. Run with
    /// `EXP_PLAN_SHOTS=/tmp/plan cargo test -p ui -- --ignored
    /// plan_page_wide_pictures --nocapture`.
    #[test]
    #[ignore]
    fn plan_page_wide_pictures() {
        use gpui::{AppContext as _, Entity, IntoElement, Render};

        const ID: &str = "plan-wide";
        let dir = std::env::var("EXP_PLAN_SHOTS").expect("EXP_PLAN_SHOTS = the output folder");
        fn card() -> SessionChatRow {
            let message = MessageRow {
                id: ID.to_string(),
                conversation_id: "plan-wide-conversation".to_string(),
                session_id: SESSION_ID.to_string(),
                author_kind: Some("agent".to_string()),
                author_session_id: Some(SESSION_ID.to_string()),
                card: Some(serde_json::json!({
                    "kind": "plan",
                    "title": "Phone setup flow",
                    "pages": [
                        { "title": "Setting things up", "text": "The phone walks through pairing, then the first sync.\n\n![ios pairing](/api/attachments/00000000-0000-4000-8000-000000000001)\n![ios first sync](/api/attachments/00000000-0000-4000-8000-000000000001)", "pictures": [], "question": null },
                        { "title": "The editor", "text": "The editor opens on an empty canvas with the chat docked.\n\n![web editor new](/api/attachments/00000000-0000-4000-8000-000000000002)\n![web editor preview](/api/attachments/00000000-0000-4000-8000-000000000003)\n![web editor data](/api/attachments/00000000-0000-4000-8000-000000000004)\n![web editor versions](/api/attachments/00000000-0000-4000-8000-000000000005)\n\nOn the phone it reads:\n\n![ios editor](/api/attachments/00000000-0000-4000-8000-000000000001)", "pictures": [], "question": null },
                    ],
                    "decision": null,
                })),
                ..Default::default()
            };
            domain::session_tree::ask_card_row(&message).expect("a plan card")
        }
        struct Host {
            images: Entity<ImageCache>,
            state: PlanPageState,
        }
        impl Render for Host {
            fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                let row = card();
                let header = crate::session_chat::item_header(&PLAN_PAGE.copy.title, None, std::rc::Rc::new(|_, _| {}), cx);
                let page = crate::plan_page::plan_page(
                    crate::plan_page::PlanPageProps { row: &row, text: &ChatText::default(), images: &self.images, state: &self.state, answer: true },
                    window,
                    cx,
                );
                v_flex()
                    .size_full()
                    .bg(crate::dock::card_fill())
                    .child(header)
                    .child(div().flex_1().min_h_0().w_full().child(page))
            }
        }
        let mut cx = gpui::HeadlessAppContext::with_platform(crate::test_text_system(), std::sync::Arc::new(crate::shell_bench::Assets), gpui_platform::current_headless_renderer);
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let window = cx
            .open_window(gpui::size(px(2560.), px(1400.)), |_, cx| {
                cx.new(|cx| Host {
                    images: cx.new(|_| {
                        // A portrait phone (`…01`) and four landscape screens.
                        let mut cache = ImageCache::new(None);
                        let pictures: [(&str, [u8; 3], [u8; 3], u32, u32); 5] = [
                            ("00000000-0000-4000-8000-000000000001", [99, 102, 241], [236, 72, 153], 590, 1278),
                            ("00000000-0000-4000-8000-000000000002", [16, 185, 129], [59, 130, 246], 960, 600),
                            ("00000000-0000-4000-8000-000000000003", [245, 158, 11], [239, 68, 68], 960, 600),
                            ("00000000-0000-4000-8000-000000000004", [59, 130, 246], [139, 92, 246], 960, 600),
                            ("00000000-0000-4000-8000-000000000005", [20, 184, 166], [132, 204, 22], 960, 600),
                        ];
                        for (id, from, to, w, h) in pictures {
                            cache.insert_bytes(format!("/api/attachments/{id}"), "image/png", crate::specimen_pictures::picture_png(from, to, w, h));
                        }
                        cache
                    }),
                    state: PlanPageState::default(),
                })
            })
            .expect("a headless window");
        let frames = |cx: &mut gpui::HeadlessAppContext| {
            // The pictures decode off the main thread: frames until they paint.
            for _ in 0..12 {
                cx.update_window(window.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })
                .expect("a frame draws");
                cx.run_until_parked();
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
        };
        for step in 0..2 {
            cx.update(|cx| crate::plan_card::set_step(ID, step, cx));
            frames(&mut cx);
            cx.capture_screenshot(window.into()).expect("a capture").save(format!("{dir}/desktop-plan-page-wide-{step}.png")).expect("saved");
        }
        std::mem::forget(cx);
    }

    /// #EXP-2550 INLINE ANSWER FIELD pictures: THE plan page on its question
    /// step with the free text typed IN the page (the field expanded,
    /// focused, its ring). Run with `EXP_PLAN_SHOTS=/tmp/plan cargo test -p
    /// ui -- --ignored plan_page_answer_field_pictures --nocapture`.
    #[test]
    #[ignore]
    fn plan_page_answer_field_pictures() {
        use gpui::{AppContext as _, IntoElement, Render};

        let dir = std::env::var("EXP_PLAN_SHOTS").expect("EXP_PLAN_SHOTS = the output folder");
        struct Host;
        impl Render for Host {
            fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                render(window, cx)
            }
        }
        let mut cx = gpui::HeadlessAppContext::with_platform(crate::test_text_system(), std::sync::Arc::new(crate::shell_bench::Assets), gpui_platform::current_headless_renderer);
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            // The question step (#EXP-2667: page 1 carries "How should
            // clients address…", drawn in THE pinned footer).
            crate::plan_card::seed_draft(MESSAGE_ID, 0, &[], cx);
        });
        let window = cx.open_window(gpui::size(px(WIDE.0), px(WIDE.1)), |_, cx| cx.new(|_| Host)).expect("a headless window");
        let frames = |cx: &mut gpui::HeadlessAppContext| {
            for _ in 0..4 {
                cx.update_window(window.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })
                .expect("a frame draws");
                cx.run_until_parked();
            }
        };
        frames(&mut cx);
        cx.capture_screenshot(window.into()).expect("a capture").save(format!("{dir}/desktop-plan-page-field-rest.png")).expect("saved");
        cx.update_window(window.into(), |_, window, cx| {
            let state = crate::plan_card::field_state(MESSAGE_ID, "endpoint", cx).expect("the question's free text");
            crate::plan_card::expand_field(MESSAGE_ID, "endpoint", &state, window, cx);
        })
        .expect("focused");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            assert!(crate::plan_card::field_open(MESSAGE_ID, "endpoint", cx).expanded, "expanded in place");
            let state = crate::plan_card::field_state(MESSAGE_ID, "endpoint", cx).expect("the question's free text");
            state.update(cx, |state, cx| state.insert("One endpoint per team, but keep the per-app path as an alias\nfor the clients we already shipped.", window, cx));
        })
        .expect("typed");
        std::thread::sleep(std::time::Duration::from_millis(domain::decision_card::DECISION_CARD.layout.field_expand_ms + 50));
        frames(&mut cx);
        cx.capture_screenshot(window.into()).expect("a capture").save(format!("{dir}/desktop-plan-page-field.png")).expect("saved");
        std::mem::forget(cx);
    }

    /// #EXP-2667: in a pane narrow enough that the centred column runs into
    /// the Assistant FAB's corner, the footer's controls end beside the
    /// circle (THE pinned foot), never under it.
    #[gpui::test]
    #[cfg_attr(not(debug_assertions), ignore = "debug_bounds reads gpui debug selectors (debug_assertions only)")]
    async fn the_footer_controls_end_beside_the_fab(cx: &mut gpui::TestAppContext) {
        use gpui::{IntoElement, Render};

        struct Host;
        impl Render for Host {
            fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                div().relative().size_full().child(render(window, cx)).child(crate::assistant_fab::circle_for_picture())
            }
        }
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (_view, cx) = cx.add_window_view(|_, _| Host);
        cx.simulate_resize(gpui::size(px(900.), px(720.)));
        for _ in 0..4 {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
        let circle = cx.debug_bounds(crate::assistant_fab::TEST_IDS.0).expect("the FAB paints");
        let controls = cx.debug_bounds(crate::plan_page::PLAN_FOOTER_CONTROLS).expect("the footer paints");
        assert!(controls.bottom() > circle.top(), "the controls sit level with the circle: {controls:?} {circle:?}");
        assert!(
            controls.right() + px(domain::agent_settings::ASSISTANT_FAB.inset) <= circle.left(),
            "Next ends beside the FAB: {controls:?} {circle:?}"
        );
    }

    /// #EXP-2667 pictures: THE plan page in a narrow pane (900 px) with the
    /// Assistant FAB in its corner. Run with `EXP_PLAN_SHOTS=/tmp/plan cargo
    /// test -p ui -- --ignored plan_page_fab_pictures --nocapture`.
    #[test]
    #[ignore]
    fn plan_page_fab_pictures() {
        use gpui::{AppContext as _, IntoElement, Render};

        let dir = std::env::var("EXP_PLAN_SHOTS").expect("EXP_PLAN_SHOTS = the output folder");
        struct Host;
        impl Render for Host {
            fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                div().relative().size_full().child(render(window, cx)).child(crate::assistant_fab::circle_for_picture())
            }
        }
        let mut cx = gpui::HeadlessAppContext::with_platform(crate::test_text_system(), std::sync::Arc::new(crate::shell_bench::Assets), gpui_platform::current_headless_renderer);
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let window = cx.open_window(gpui::size(px(900.), px(720.)), |_, cx| cx.new(|_| Host)).expect("a headless window");
        for _ in 0..6 {
            cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("a frame draws");
            cx.run_until_parked();
        }
        cx.capture_screenshot(window.into()).expect("a capture").save(format!("{dir}/desktop-plan-page-fab.png")).expect("saved");
        std::mem::forget(cx);
    }

    /// The entry paints twice in a window (the panel's fields are built
    /// between the frames) and settles.
    #[gpui::test]
    async fn the_plan_page_entry_paints_and_settles(cx: &mut gpui::TestAppContext) {
        use gpui::{IntoElement, Render};

        struct Host;

        impl Render for Host {
            fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                let _span = tracing::trace_span!("render", view = "Host").entered();
                render(window, cx)
            }
        }

        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (_view, cx) = cx.add_window_view(|_, _| Host);
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
    }
}
