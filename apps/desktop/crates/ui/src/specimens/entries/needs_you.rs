//! #FEED-191, #EXP-2779: `needs-you` (`fixtures/needs-you.json`; web entry
//! `needs-you`, iOS + Android twins): the phones' entry row (the Archived row's
//! box, drawn here for parity: the IDE itself takes the rail's entry), then
//! `specimenCases` in THE list of decision cards.

use gpui::{div, px, AnyElement, App, Div, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window};
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _};

use domain::chats::CHATS;
use domain::needs_you::{NeedsYouKind, NeedsYouOpens, NeedsYouRow, NEEDS_YOU};
use domain::rows::MessageRow;

use crate::icons::registry;
use crate::markdown::ImageCache;
use crate::needs_you::Entry;

pub(crate) const ID: &str = "needs-you";
pub(crate) const OWNER: &str = "FEED-191";

/// The specimen's card width (web's `NeedsYouSpecimen` default).
const WIDTH: f32 = 720.;

const NEEDS_YOU_JSON: &str = include_str!("../../../../../../../packages/domain-contract/fixtures/needs-you.json");

fn fixture() -> serde_json::Value {
    serde_json::from_str(NEEDS_YOU_JSON).expect("needs-you.json parses")
}

/// A specimen card, its step and its picks by question id.
struct Specimen {
    entry: Entry,
    step: usize,
    picks: Vec<(String, Vec<String>)>,
}

/// `specimenCases`: each entry's card, as the synced message would carry it.
fn specimens() -> Vec<Specimen> {
    let fixture = fixture();
    let cases = fixture["specimenCases"].as_array().expect("specimenCases");
    cases
        .iter()
        .map(|case| {
            let text = |key: &str| case[key].as_str().unwrap_or_else(|| panic!("specimenCases.{key}")).to_string();
            let id = text("messageId");
            let message = MessageRow { id: id.clone(), session_id: id.clone(), card: Some(case["card"].clone()), ..MessageRow::default() };
            let plan = case["card"]["kind"] == "plan";
            let row = NeedsYouRow {
                message_id: id.clone(),
                session_id: id.clone(),
                root_id: id,
                kind: if plan { NeedsYouKind::Plan } else { NeedsYouKind::Question },
                opens: if plan { NeedsYouOpens::Plan } else { NeedsYouOpens::Card },
                title: String::new(),
                chat: text("chat"),
                meta: String::new(),
                age: text("age"),
                created_at: String::new(),
            };
            let picks = case["draft"]["picks"].as_object().expect("draft.picks");
            Specimen {
                entry: Entry { row, card: domain::session_tree::ask_card_row(&message), team_id: None, team: None },
                step: case["draft"]["step"].as_u64().unwrap_or(0) as usize,
                picks: picks.iter().map(|(question, labels)| (if plan { question.clone() } else { crate::plan_card::QUESTION_KEY.to_string() }, serde_json::from_value(labels.clone()).expect("labels"))).collect(),
            }
        })
        .collect()
}

/// The phones' entry: the glyph in the needs-you tone centred in the lead
/// disc's column, the title, the count Badge in the same tone trailing.
fn entry_row(count: usize, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let yellow = theme::tokens::YELLOW.to_hsla();
    h_flex()
        .id(SharedString::from(NEEDS_YOU.test_ids.entry.clone()))
        .w_full()
        .gap_4()
        .items_center()
        .child(
            div()
                .w(px(CHATS.shell.lead_disc))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .child(Icon::new(registry::NAV_NEEDS_YOU).with_size(px(CHATS.shell.archived_glyph)).text_color(yellow)),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_center()
                .py_3()
                .border_b_1()
                .border_color(theme::tokens::glass::STROKE_ROW.to_hsla())
                .child(div().flex_1().min_w_0().truncate().text_size(px(15.)).font_weight(FontWeight::MEDIUM).text_color(theme.foreground).child(SharedString::from(NEEDS_YOU.copy.entry.clone())))
                .child(
                    div()
                        .flex_shrink_0()
                        .min_w(px(20.))
                        .h(px(20.))
                        .px_1p5()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(yellow)
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if theme::is_light() { gpui::white() } else { gpui::black() })
                        .child(SharedString::from(count.to_string())),
                ),
        )
        .into_any_element()
}

pub(crate) fn render(window: &mut Window, cx: &mut App) -> Div {
    let images = window.use_keyed_state("sg-needs-you-images", cx, |_, _| ImageCache::new(None)).clone();
    let mut entries = Vec::new();
    for Specimen { entry, step, picks } in specimens() {
        let picks: Vec<(&str, Vec<&str>)> = picks.iter().map(|(question, labels)| (question.as_str(), labels.iter().map(String::as_str).collect())).collect();
        let picks: Vec<(&str, &[&str])> = picks.iter().map(|(question, labels)| (*question, labels.as_slice())).collect();
        crate::plan_card::seed_draft(&entry.row.message_id, step, &picks, cx);
        entries.push(entry);
    }
    let count = entries.len();
    let list = crate::needs_you::needs_you_list(entries, &images, window, cx);
    let background = cx.theme().background;
    v_flex().items_start().child(
        v_flex()
            .id("needs-you-specimen")
            .w(px(WIDTH))
            .p(px(20.))
            .gap_4()
            .rounded(px(24.))
            .border_1()
            .border_color(theme::tokens::glass::STROKE_CARD.to_hsla())
            .bg(background)
            .child(entry_row(count, cx))
            .child(list),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `specimenCases` draws whole cards: a plan's steps, a question's options.
    #[test]
    fn the_specimen_is_the_fixtures_cards() {
        let cards = specimens();
        assert_eq!(cards.iter().map(|card| card.entry.row.kind).collect::<Vec<_>>(), [NeedsYouKind::Plan, NeedsYouKind::Question, NeedsYouKind::Plan]);
        assert!(cards.iter().all(|card| card.entry.card.is_some()));
        assert_eq!(cards[2].step, 3, "the last one waits on Review");
        assert_eq!(cards[1].picks, [(crate::plan_card::QUESTION_KEY.to_string(), vec!["Keep zinc".to_string()])]);
    }
}
