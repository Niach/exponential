//! The ask card's building blocks, shared with the plan and elicitation cards.

use super::*;

/// EXP-1191: an option row's number key — the web `kbd` at the RIGHT end of
/// the row: a 4px-rounded hairline chip, monospace 10px on a 16px line,
/// muted (on the primary row the primary foreground at 30% / 80%).
pub(super) fn key_chip(index: usize, primary: bool, cx: &App) -> Option<AnyElement> {
    let digit = (index < 9).then(|| (index + 1).to_string())?;
    let (border, text) = if primary {
        let fg = cx.theme().primary_foreground;
        (fg.opacity(0.3), fg.opacity(0.8))
    } else {
        (
            theme::tokens::glass::STROKE_CARD.to_hsla(),
            cx.theme().muted_foreground,
        )
    };
    Some(
        div()
            .flex_shrink_0()
            .px_1()
            .rounded(px(4.))
            .border_1()
            .border_color(border)
            .text_size(px(10.))
            .line_height(px(16.))
            .font_family(theme::terminal::FONT_FAMILY)
            .text_color(text)
            .child(SharedString::from(digit))
            .into_any_element(),
    )
}

/// EXP-1316 — ONE option row of THE question / plan card (the session
/// view's and the chat's, EXP-788/EXP-1191): a full-width button, the
/// label column (its description under it) and the number key chip at the
/// right end. `primary` = the promoted option (the app's PRIMARY button),
/// `picked` = the glass active fill, `highlighted` = the keyboard cursor's
/// strong stroke. The caller wires the click.
#[allow(clippy::too_many_arguments)] // every flag is a render decision
pub(crate) fn ask_option_button(
    id: impl Into<gpui::ElementId>,
    label: String,
    description: Option<String>,
    primary: bool,
    picked: bool,
    highlighted: bool,
    index: usize,
    cx: &App,
) -> Button {
    let trailing = key_chip(index, primary, cx);
    ask_option_button_trailing(id, label, description, primary, picked, highlighted, None, trailing, cx)
}

/// EXP-1280 — a CHOICE row of the plan / question card (plan-card.json
/// `card`): THE option row; single = the foreground check glyph at its
/// right end when picked, multi = a leading checkbox (THE square,
/// `controls::checkbox`) and no trailing check (a choice toggles; it never answers by itself, so
/// it carries no number key).
pub(crate) fn ask_choice_button(
    id: impl Into<gpui::ElementId>,
    label: String,
    description: Option<String>,
    picked: bool,
    multi: bool,
    cx: &App,
) -> Button {
    // THE checkbox (the button's click toggles it; the box only paints).
    let leading = multi.then(|| {
        crate::controls::checkbox("choice-check", picked.into(), false, cx).aria_label(label.clone()).into_any_element()
    });
    let check = (picked && !multi)
        .then(|| Icon::new(registry::UI_CHECK).xsmall().flex_shrink_0().text_color(cx.theme().foreground).into_any_element());
    ask_option_button_trailing(id, label, description, false, picked, false, leading, check, cx)
}

/// [`ask_option_button`] with any `trailing` element at the row's right end.
#[allow(clippy::too_many_arguments)] // every flag is a render decision
pub(super) fn ask_option_button_trailing(
    id: impl Into<gpui::ElementId>,
    label: String,
    description: Option<String>,
    primary: bool,
    picked: bool,
    highlighted: bool,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
    cx: &App,
) -> Button {
    let muted = cx.theme().muted_foreground;
    let label_color = if primary { cx.theme().primary_foreground } else { cx.theme().foreground };
    let mut button = Button::new(id)
        .accessibility_label(label.clone())
        .cursor_pointer()
        .w_full()
        .h_auto()
        .min_h(px(domain::plan_card::card().row_min_height))
        .px_3()
        .py_1p5()
        .rounded(px(domain::plan_card::card().row_radius));
    button = if primary {
        button.with_variant(ButtonVariant::Primary)
    } else if picked {
        let fill = theme::tokens::glass::FILL_ACTIVE.to_hsla();
        // Hover/pressed step one rung up the same white ladder.
        let raised = theme::tokens::glass::STROKE_ACTIVE.to_hsla();
        button
            .custom(
                gpui_component::button::ButtonCustomVariant::new(cx)
                    .color(fill)
                    .hover(raised)
                    .active(raised)
                    .foreground(cx.theme().foreground),
            )
            .border_color(theme::tokens::glass::STROKE_ACTIVE.to_hsla())
    } else {
        button.outline()
    };
    if highlighted {
        button = button.border_color(theme::tokens::glass::STROKE_STRONG.to_hsla());
    }
    let description = description.filter(|text| !text.trim().is_empty());
    button.child(
        // EXP-1191: web — the label column, then the key chip at
        // the RIGHT end of the row.
        h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .items_center()
            .children(leading)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .gap_0p5()
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_left()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(label_color)
                            .child(SharedString::from(label)),
                    )
                    .when_some(description, |this, description| {
                        this.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_left()
                                .text_2xs()
                                .text_color(if primary { label_color.opacity(0.8) } else { muted })
                                .child(SharedString::from(description)),
                        )
                    }),
            )
            .children(trailing),
    )
}

/// EXP-1316 — THE card's closed line: the check (or ×) and the chosen
/// answer / decision (`Answered` without one, `Dismissed`).
pub(crate) fn ask_resolved_line(answer: Option<&str>, dismissed: bool, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    // #EXP-1698: a long free answer wraps inside the card, the check on its first line.
    h_flex()
        .w_full()
        .min_w_0()
        .gap_1p5()
        .items_start()
        .mt_1()
        .child(
            div().flex_shrink_0().h(gpui::rems(1.)).flex().items_center().child(
                Icon::new(if dismissed { registry::UI_CLOSE } else { registry::UI_CHECK })
                    .xsmall()
                    .text_color(if dismissed { muted } else { theme::tokens::GREEN.to_hsla() }),
            ),
        )
        .child(div().debug_selector(|| "ask-resolved-text".into()).flex_1().min_w_0().text_xs().font_weight(gpui::FontWeight::MEDIUM).child(SharedString::from(if dismissed {
            "Dismissed".to_string()
        } else {
            answer.unwrap_or(&domain::plan_card::copy().answered).to_string()
        })))
        .into_any_element()
}

/// EXP-820/EXP-1316 — THE card's inline free-text field under its option
/// row: the glass text field plus the composer's round Send (`send`, wired
/// by the caller).
pub(crate) fn ask_inline_field(
    state: &Entity<InputState>,
    send: impl IntoElement,
    window: &Window,
    cx: &App,
) -> gpui::Div {
    h_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .items_center()
        .mt_0p5()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(gpui::Styled::h(crate::controls::glass_input(state, window, cx).small(), gpui::px(24.)).px_2()),
        )
        .child(send)
}

/// EXP-1191: the shared question / plan card (web `AskCard`) — the glass
/// card, 12px padding, ONE top-aligned row: the 14px accent glyph beside a
/// column holding the optional heading (12px medium, accent; `meta` = the
/// stepper's "k of n" caption), then `body`. The glyph sits on the first
/// text line, the options indent under the text.
pub(crate) fn ask_card(
    plan: bool,
    heading: Option<SharedString>,
    meta: Option<String>,
    body: gpui::Div,
    cx: &App,
) -> AnyElement {
    let meta = meta.map(|meta| {
        // EXP-698: 11px — a caption beside the heading, never a peer of it.
        div()
            .flex_shrink_0()
            .text_2xs()
            .text_color(cx.theme().muted_foreground)
            .child(SharedString::from(meta))
            .into_any_element()
    });
    ask_card_chrome(plan, heading, meta, None, body, cx).into_any_element()
}

/// [`ask_card`]'s chrome with any `meta` element beside the heading (the
/// ask dock's session caption) and an optional `back` control LEADING the
/// header row, before the kind glyph (the ask dock's focused card,
/// `fixtures/ask-dock.json`). The bare card, so a caller can make it a
/// button (the dock's compact cards).
pub(crate) fn ask_card_chrome(
    plan: bool,
    heading: Option<SharedString>,
    meta: Option<AnyElement>,
    back: Option<AnyElement>,
    body: gpui::Div,
    cx: &App,
) -> gpui::Div {
    ask_card_chrome_with(plan, heading, meta, back, None, body, cx)
}

/// [`ask_card_chrome`] with a `trailing` control at the TOP-RIGHT of the
/// header row (#EXP-1561: a waiting card's ×, `crate::waiting_cards`).
pub(crate) fn ask_card_chrome_with(
    plan: bool,
    heading: Option<SharedString>,
    meta: Option<AnyElement>,
    back: Option<AnyElement>,
    trailing: Option<AnyElement>,
    body: gpui::Div,
    cx: &App,
) -> gpui::Div {
    let accent = if plan {
        cx.theme().primary
    } else {
        theme::tokens::YELLOW.to_hsla()
    };
    let has_heading = heading.is_some() || meta.is_some();
    crate::surface::glass_card()
        .w_full()
        .min_w_0()
        .p_3()
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .items_start()
                // Web `-my-1 -ml-1`: the 24px ghost button overhangs the
                // 16px heading line instead of growing the card.
                .children(back.map(|back| div().flex_shrink_0().my(px(-4.)).ml(px(-4.)).child(back)))
                .child(
                    // Centred on the first line: the 16px heading line, or
                    // the body's 22px one.
                    div()
                        .flex_shrink_0()
                        .mt(px(if has_heading { 1. } else { 4. }))
                        .child(
                            Icon::new(if plan {
                                registry::CODING_PLAN
                            } else {
                                registry::UI_HELP
                            })
                            .with_size(px(14.))
                            .text_color(accent),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .when(has_heading, |this| {
                            this.child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .mb_1()
                                    .gap_2()
                                    .items_center()
                                    .when_some(heading, |this, heading| {
                                        this.child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(accent)
                                                .child(heading),
                                        )
                                    })
                                    .children(meta),
                            )
                        })
                        .child(body),
                )
                .children(trailing),
        )
}

/// The question body (web `text-sm text-foreground/90`).
pub(crate) fn ask_body_text(cx: &App) -> gpui::Div {
    body_text(div())
        .w_full()
        .min_w_0()
        .text_color(cx.theme().foreground.opacity(0.9))
}
