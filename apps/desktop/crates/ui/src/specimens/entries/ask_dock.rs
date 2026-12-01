//! `ask-dock` (Special components): THE ask cards on THE Dock
//! (`fixtures/ask-dock.json` + `dock.json` ×4), the IDE half of the web
//! entry (`AskDockSpecimen`, packages/ui/src/ask-dock-specimen.tsx): the
//! REAL DockCard rows of a waiting plan and question in four states: one
//! waiting plan (a single card); a plan, a question, the suggested tasks,
//! THE Queue and the queued messages piled; the pile fanned; #EXP-2293 THE
//! decision card ([`crate::decision_card`], decision-card.json) open on a
//! page with its question, on Review, folded, and a question card.

use domain::dock::{dock_rows, DockSource};
use domain::session_tree::{PlanQuestion, QuestionOption, SessionChatRow};
use gpui::{div, px, App, Div, ParentElement as _, Styled as _, Window};
use gpui_component::{v_flex, ActiveTheme as _};

use crate::markdown::ImageCache;

pub(crate) const ID: &str = "ask-dock";
pub(crate) const OWNER: &str = "EXP-1341";

// The web `AskDockSpecimen` rows, line for line.
const LONG_PLAN: &str = "## Plan: one Dock ×4\n\n1. Add `fixtures/dock.json` + the TS model, mirrored ×4.\n2. Float the waiting cards above the composer; the transcript is the one scroll.\n3. Pile several cards like the toasts; a tap opens one as a sheet.\n4. Share THE plan options: Yes · Yes, and start with a fresh context · No.\n5. Styleguide entry + scoped shots on every platform.\n6. Open the PR with the Guide.";

fn option(label: &str, description: Option<&str>) -> QuestionOption {
    QuestionOption { label: label.into(), description: description.map(str::to_string), attachment_id: None }
}

/// #EXP-2293: the approved draft's plan (decision-card.json).
const DECISION_PLAN: &str = "# Lazy-load the markdown editor\n\n## Where we are\nDeferred the shape subscribe and added a board snapshot cache: **740 ms** on the Pixel 6a.\n\n## The markdown editor\nIt loads eagerly with the first screen. Lazy-loading it saves another ~90 ms but touches the editor entry point.";

fn decision_questions() -> Vec<PlanQuestion> {
    vec![
        PlanQuestion {
            id: "q1".into(),
            prompt: "Lazy-load the markdown editor in this PR?".into(),
            multi: false,
            custom: true,
            options: vec![option("Yes, in this PR", None), option("Separate PR", None)],
        },
        PlanQuestion {
            id: "q2".into(),
            prompt: "Devices before merge".into(),
            multi: true,
            custom: false,
            options: vec![option("Pixel 6a", None), option("Galaxy A54", None), option("Moto G Power", Some("The slowest we support"))],
        },
    ]
}

fn decision_plan(id: &str) -> SessionChatRow {
    SessionChatRow::Plan {
        id: id.to_string(),
        session_id: "a".into(),
        plan: DECISION_PLAN.to_string(),
        questions: decision_questions(),
        surface: None,
        decision: None,
        fresh: false,
        answers: None,
        feedback: None,
        surface_data: None,
    }
}

fn decision_question(id: &str) -> SessionChatRow {
    SessionChatRow::Question {
        id: id.to_string(),
        session_id: "a".into(),
        question: "Open the PR now?".into(),
        options: vec![option("Yes, open it", None), option("Wait for the Pixel run", Some("About 20 minutes"))],
        custom: true,
        multi: false,
        surface: None,
        answer: None,
        answers: None,
        surface_data: None,
        answered: false,
        dismissed: None,
        elicitation: None,
    }
}

fn asks() -> Vec<DockSource> {
    vec![
        DockSource::Plan { id: "p1".into(), text: LONG_PLAN.into(), session_name: Some("Ask dock".into()), questions: 2, created_at: 10 },
        DockSource::Question {
            id: "q1".into(),
            text: "Ship both fixes in one PR, or split them?".into(),
            session_name: Some("Dock polish".into()),
            created_at: 30,
        },
    ]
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
    let single = dock_rows(&asks()[..1]);
    let mut all: Vec<DockSource> = super::dock_card::sources().into_iter().take(3).collect();
    all.extend(asks());
    let rows = dock_rows(&all);
    // #EXP-2293: THE decision card at rest: a page with its question (a
    // pick made), Review (every answer), a question card; and folded.
    let text = crate::session_chat::ChatText::default();
    let (page_row, review_row, question_row) = (decision_plan("sg-decision-page"), decision_plan("sg-decision-review"), decision_question("sg-decision-question"));
    crate::plan_card::seed_draft("sg-decision-page", 2, &[("q1", &["Yes, in this PR"])], cx);
    crate::plan_card::seed_draft("sg-decision-review", 4, &[("q1", &["Yes, in this PR"]), ("q2", &["Pixel 6a", "Galaxy A54"])], cx);
    crate::plan_card::seed_draft("sg-decision-question", 0, &[("", &["Yes, open it"])], cx);
    let card = |row: &SessionChatRow, window: &mut Window, cx: &mut App| {
        crate::dock::sheet_host(|| crate::decision_card::decision_card(row, None, &text, true, &images, window, cx))
    };
    let page = card(&page_row, window, cx);
    let review = card(&review_row, window, cx);
    let question = card(&question_row, window, cx);
    let mut folded = dock_rows(&[DockSource::Plan { id: "sg-decision-page".into(), text: DECISION_PLAN.into(), session_name: None, questions: 2, created_at: 0 }]).remove(0);
    crate::decision_card::fold_row(&mut folded, &page_row, None);
    v_flex()
        .w(px(672.))
        .gap_6()
        .child(case("One waiting plan", crate::dock::dock_card(&single[0], 0., None, cx), cx))
        .child(case(
            "A plan, a question, the suggested tasks, the Queue and the queued messages, piled",
            super::dock_card::pile_specimen("sg-ask-dock-pile", &rows, false, window, cx),
            cx,
        ))
        .child(case("The pile fanned (hover or a tap)", super::dock_card::pile_specimen("sg-ask-dock-fan", &rows, true, window, cx), cx))
        .child(case("The decision card: a page", page, cx))
        .child(case("The decision card: Review", review, cx))
        .child(case("A question card", question, cx))
        .child(case("Folded", crate::dock::dock_card(&folded, 0., None, cx), cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pile's rows are the web specimen's (`[...STATE, ...ASKS]`), in
    /// the Dock's order.
    #[test]
    fn the_pile_is_the_state_then_the_asks() {
        let mut all: Vec<DockSource> = super::super::dock_card::sources().into_iter().take(3).collect();
        all.extend(asks());
        let ids: Vec<String> = dock_rows(&all).into_iter().map(|row| row.id).collect();
        assert_eq!(ids, ["queued", "tasks", "m4", "p1", "q1"]);
        assert_eq!(dock_rows(&asks()[..1])[0].meta.as_deref(), Some("2 questions"));
    }
}
