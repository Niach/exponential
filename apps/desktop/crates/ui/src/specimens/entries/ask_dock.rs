//! `ask-dock` (Special components): #EXP-2293 THE decision card
//! (`fixtures/decision-card.json` ×4, [`crate::decision_card`]), the IDE
//! half of the web entry (`AskDockSpecimen`,
//! packages/ui/src/ask-dock-specimen.tsx, the CANONICAL one): a waiting
//! plan open over the composer on its second page, the same plan on Review
//! (answers, notes, Request changes · Approve), a question card, and the
//! band with the plan folded to its one-row DockCard in the pile.

use domain::dock::{dock_rows, DockQueue, DockQueueCompleted, DockQueueItem, DockQueueTodo, DockSource};
use domain::session_tree::{ChatPlanPage, PlanQuestion, QuestionOption, SessionChatRow};
use gpui::{div, px, App, Div, ParentElement as _, Styled as _, Window};
use gpui_component::{v_flex, ActiveTheme as _};

use crate::markdown::ImageCache;

pub(crate) const ID: &str = "ask-dock";
pub(crate) const OWNER: &str = "EXP-1341";

// The web `AskDockSpecimen` content, line for line.
const PLAN_TEXT: &str = "# Lazy-load the markdown editor\n\n## Where we are\n\nCold start is down to **740 ms** on the Pixel 6a, under the 800 ms target.\n\n## The markdown editor\n\nIt loads eagerly with the first screen. Lazy-loading it saves another ~90 ms but touches the editor entry point.";

/// #EXP-2326: a long question, wrapped whole in the open card's headline.
const QUESTION: &str = "Cold start is at **740 ms** on the Pixel 6a, under the 800 ms target, and the Galaxy A54 run is still going (about two more minutes). Lazy-loading the markdown editor would save another ~90 ms, but it touches the editor entry point that #EXP-2283 also changes, so the diff gets bigger and the review slower.\n\nOpen the PR now with what we have, or also lazy-load the editor first?";

fn option(label: &str, description: Option<&str>) -> QuestionOption {
    QuestionOption { label: label.into(), description: description.map(str::to_string), attachment_id: None }
}

fn questions() -> Vec<PlanQuestion> {
    vec![
        PlanQuestion {
            id: "q-lazy".into(),
            prompt: "Lazy-load the markdown editor in this PR?".into(),
            multi: false,
            custom: true,
            options: vec![option("Yes, in this PR", None), option("Separate PR", None)],
        },
        PlanQuestion {
            id: "q-devices".into(),
            prompt: "Which devices must pass before merge?".into(),
            multi: true,
            custom: false,
            options: vec![option("Pixel 6a", Some("CI device")), option("Galaxy A54", Some("Slowest we support"))],
        },
    ]
}

pub(crate) fn plan(id: &str) -> SessionChatRow {
    SessionChatRow::Plan {
        id: id.to_string(),
        session_id: "a".into(),
        plan: PLAN_TEXT.to_string(),
        questions: questions(),
        pages: vec![
            ChatPlanPage::text(None, "# Lazy-load the markdown editor"),
            // #EXP-2331 (plan-card.json `designSystem.specimen`): the page the
            // open card shows carries a view in the pinned design system.
            ChatPlanPage {
                surface: domain::session_tree::card_surface(Some(&specimen_page_surface())),
                ..ChatPlanPage::text(Some("Where we are"), "Cold start is down to **740 ms** on the Pixel 6a, under the 800 ms target.")
            },
            ChatPlanPage::text(
                Some("The markdown editor"),
                "It loads eagerly with the first screen. Lazy-loading it saves another ~90 ms but touches the editor entry point.",
            ),
            ChatPlanPage::question("q-lazy"),
            ChatPlanPage::question("q-devices"),
        ],
        surface: None,
        decision: None,
        fresh: false,
        answers: None,
        feedback: None,
        surface_data: None,
        withdrawn: None,
        withdrawn_reason: None,
        title: None,
    }
}

/// #EXP-2331: the specimen's page view, its pin on it.
fn specimen_page_surface() -> serde_json::Value {
    let (pin, _, surface) = domain::plan_card::design_system_specimen();
    let mut surface = surface;
    surface["designSystem"] = serde_json::to_value(pin).unwrap_or_default();
    surface
}

/// #EXP-2331: the pinned version's theme, primed (no network).
fn prime_specimen_theme(cx: &mut App) {
    let (pin, document, _) = domain::plan_card::design_system_specimen();
    let theme = domain::design_systems::stamp_theme(&document, &pin.id, pin.name.as_deref().unwrap_or_default(), domain::design_systems::VersionPick::Number(pin.version));
    let density = document.get("density").and_then(serde_json::Value::as_str).unwrap_or("default").to_string();
    let look = crate::themed_surface::ThemedLook::stamped(&theme, eui_core::theme::Mode::Dark, &density);
    crate::plan_card::prime_card_theme(&pin, look, cx);
}

pub(crate) fn question() -> SessionChatRow {
    SessionChatRow::Question {
        id: "specimen-question".into(),
        session_id: "a".into(),
        question: QUESTION.into(),
        options: vec![
            option("Also lazy-load the editor", Some("~90 ms more, touches the editor entry point")),
            option("Open the PR with what we have", Some("Target is met; keep the diff small")),
        ],
        custom: false,
        multi: false,
        surface: None,
        answer: None,
        answers: None,
        surface_data: None,
        answered: false,
        dismissed: None,
        elicitation: None,
        withdrawn: None,
        withdrawn_reason: None,
    }
}

/// The band's other card (web `STATE`): THE Queue.
fn state() -> Vec<DockSource> {
    vec![DockSource::Tasks {
        session_name: None,
        queue: Some(DockQueue {
            todo: DockQueueTodo {
                title: "3 to do".into(),
                items: vec![DockQueueItem { label: "Measuring on the Galaxy A54".into(), description: Some("2m 35s".into()), state: "running".into() }],
            },
            completed: Some(DockQueueCompleted { title: "2 completed".into() }),
        }),
    }]
}

fn case(label: &'static str, body: impl gpui::IntoElement, cx: &App) -> Div {
    v_flex()
        .w_full()
        .gap_1p5()
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(label))
        .child(body)
}

pub(crate) fn render(window: &mut Window, cx: &mut App) -> Div {
    let images = window.use_keyed_state("sg-ask-dock-images", cx, |_, _| ImageCache::new(None)).clone();
    let text = crate::session_chat::ChatText::default();
    prime_specimen_theme(cx);
    let (page_row, review_row, question_row, folded) =
        (plan("specimen-plan-page"), plan("specimen-plan-review"), question(), plan("specimen-plan-folded"));
    crate::plan_card::seed_draft("specimen-plan-page", 1, &[("q-lazy", &["Yes, in this PR"])], cx);
    crate::plan_card::seed_draft("specimen-plan-review", 5, &[("q-lazy", &["Yes, in this PR"]), ("q-devices", &["Pixel 6a", "Galaxy A54"])], cx);
    // #EXP-2550: Review's notes typed IN the card (the field expanded).
    crate::plan_card::seed_field("specimen-plan-review", crate::answer_attachments::NOTES_KEY, "Keep the A54 numbers in the PR description.\nMeasure cold start twice.", cx);
    crate::plan_card::seed_draft("specimen-question", 0, &[(crate::plan_card::QUESTION_KEY, &["Open the PR with what we have"])], cx);
    let card = |row: &SessionChatRow, window: &mut Window, cx: &mut App| {
        crate::dock::sheet_host(|| crate::decision_card::decision_card(row, None, &text, true, &images, window, cx))
    };
    let page = card(&page_row, window, cx);
    let review = card(&review_row, window, cx);
    let asked = card(&question_row, window, cx);
    let mut sources = state();
    sources.push(DockSource::Plan { id: folded.id().into(), text: PLAN_TEXT.into(), session_name: None, questions: 2, created_at: 1 });
    let mut rows = dock_rows(&sources);
    for row in rows.iter_mut() {
        if row.id == folded.id() {
            crate::decision_card::fold_row(row, &folded, None, cx);
        }
    }
    let collected: Vec<_> = crate::decision_card::collected_dock_row(&[&folded, &question_row], cx).into_iter().collect();
    v_flex()
        .w(px(672.))
        .gap_6()
        .child(case(
            "Arrived while reading earlier messages: one row",
            super::dock_card::pile_specimen("sg-ask-dock-collected", &collected, true, window, cx),
            cx,
        ))
        .child(case("A waiting plan over the composer: its second page", page, cx))
        .child(case("Review: the answers, notes, Request changes or Approve", review, cx))
        .child(case("A question", asked, cx))
        .child(case(
            "Folded: the one-row card in the pile",
            super::dock_card::pile_specimen("sg-ask-dock-folded", &rows, true, window, cx),
            cx,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The web specimen's plan: five pages (the h1 alone is the first),
    /// then Review; folded, its meta is the counts line.
    #[gpui::test]
    fn the_specimen_plan_has_five_pages(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let model = crate::decision_card::model_of(&plan("p"), cx);
            assert_eq!(model.pages.len(), 5);
            assert_eq!(model.title, "Lazy-load the markdown editor");
            let mut rows = dock_rows(&[DockSource::Plan { id: "p".into(), text: PLAN_TEXT.into(), session_name: None, questions: 2, created_at: 1 }]);
            crate::decision_card::fold_row(&mut rows[0], &plan("p"), None, cx);
            assert_eq!(rows[0].meta.as_deref(), Some("5 pages · 2 questions"));
            assert_eq!(rows[0].label, "Needs you · Plan");
        });
    }

    /// #EXP-2326: the question card's title is the WHOLE prompt (the open
    /// headline wraps it); folded it is its first plain line.
    #[gpui::test]
    fn the_question_headline_is_the_whole_prompt(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let model = crate::decision_card::model_of(&question(), cx);
            let title = model.title.clone();
            assert_eq!(title, QUESTION);
            let open = domain::decision_card::decision_headline(model.kind, &title, false);
            assert!(open.markdown && open.lines.is_none());
            let folded = domain::decision_card::decision_headline(model.kind, &title, true);
            assert!(folded.text.starts_with("Cold start is at 740 ms") && !folded.text.contains("Open the PR now"));
        });
    }
}
