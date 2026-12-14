//! #FEED-191: `needs-you` (`fixtures/needs-you.json`; web entry `needs-you`,
//! iOS + Android twins): `cases[1]`'s rows in THE inbox page's reading row and
//! the phones' entry row (the Archived row's box, drawn here for parity: the IDE
//! itself takes the rail's entry). #EXP-2765: then `specimen.heldCard` (a held
//! PR's question card row, newest first puts it last); no PR row.

use gpui::{div, px, AnyElement, App, Div, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window};
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _};

use domain::chats::CHATS;
use domain::needs_you::{needs_you, NeedsYouInput, NEEDS_YOU};

use crate::icons::registry;

pub(crate) const ID: &str = "needs-you";
pub(crate) const OWNER: &str = "FEED-191";

/// The specimen's card width (web's `NeedsYouSpecimen` default).
const WIDTH: f32 = 560.;

const NEEDS_YOU_JSON: &str = include_str!("../../../../../../../packages/domain-contract/fixtures/needs-you.json");

fn fixture() -> serde_json::Value {
    serde_json::from_str(NEEDS_YOU_JSON).expect("needs-you.json parses")
}

/// `cases[1]`: the fold of its input.
fn specimen_rows() -> Vec<domain::needs_you::NeedsYouRow> {
    let input: NeedsYouInput = serde_json::from_value(fixture()["cases"][1]["input"].clone()).expect("cases[1] input");
    needs_you(&input)
}

/// #EXP-2765: `cases[1]`'s rows, then `specimen.heldCard` (a held PR's
/// server-posted question card: a plain `question` row with its Dismiss).
fn specimen_with_held() -> Vec<domain::needs_you::NeedsYouRow> {
    let fixture = fixture();
    let card = &fixture["specimen"]["heldCard"];
    let text = |key: &str| card[key].as_str().unwrap_or_else(|| panic!("specimen.heldCard.{key}")).to_string();
    assert_eq!((text("kind").as_str(), text("opens").as_str()), ("question", "card"));
    let held = domain::needs_you::NeedsYouRow {
        message_id: text("messageId"),
        session_id: text("sessionId"),
        root_id: text("rootId"),
        kind: domain::needs_you::NeedsYouKind::Question,
        opens: domain::needs_you::NeedsYouOpens::Card,
        title: text("title"),
        chat: text("chat"),
        meta: text("meta"),
        age: text("age"),
        created_at: text("createdAt"),
    };
    let mut rows = specimen_rows();
    rows.push(held);
    rows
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
                        .text_color(gpui::black())
                        .child(SharedString::from(count.to_string())),
                ),
        )
        .into_any_element()
}

pub(crate) fn render(_window: &mut Window, cx: &mut App) -> Div {
    let rows = specimen_with_held();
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
            .child(entry_row(rows.len(), cx))
            .child(crate::needs_you::needs_you_list(&rows, &|_| None, cx)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cases[1]`'s fold names its plan and its question, newest first.
    #[test]
    fn the_specimen_is_the_fixture_fold() {
        let rows = specimen_rows();
        assert!(!rows.is_empty());
        assert!(rows.iter().any(|row| row.kind == domain::needs_you::NeedsYouKind::Plan));
        assert!(rows.iter().any(|row| row.kind == domain::needs_you::NeedsYouKind::Question));
    }

    /// #EXP-2765: `specimen.heldCard` last under `cases[1]`'s rows, a plain
    /// question row; no PR row.
    #[test]
    fn the_specimen_adds_the_held_card_last() {
        let rows = specimen_with_held();
        assert_eq!(rows.len(), specimen_rows().len() + 1);
        let last = rows.last().unwrap();
        assert_eq!(last.kind, domain::needs_you::NeedsYouKind::Question);
        assert_eq!(last.title, "Merge #14: Palette tokens for the chat list?");
        assert!(rows.iter().all(|row| row.kind != domain::needs_you::NeedsYouKind::Pr));
    }
}
