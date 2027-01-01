//! #EXP-2293 THE DECISION CARD ×desktop (`fixtures/decision-card.json`, its
//! `$comment` is the spec; web `packages/ui decision-card.tsx`, iOS ExpUI
//! `DecisionCard.swift`, Android `ui/components/DecisionCard.kt`; model
//! [`domain::decision_card`]): the band's FRONT waiting plan or question,
//! pinned OPEN directly above the composer ([`crate::dock::band`]), paged
//! (one step per plan page, then Review), quiet (the card surface, a hairline
//! stroke; the ONLY colour = the amber status dot). Its fold glyph folds it
//! to THE one-row DockCard ([`fold_row`]); pressing that row unfolds it as
//! the front card ([`bring_front`]).
//!
//! The answers in progress (picks, free text, notes) and the step are THE
//! card draft of [`crate::plan_card`] keyed by the message id, shared with
//! THE plan page ([`crate::plan_page`]) on this client; the decision goes
//! through THE answer path (`sessions.answer`) unchanged.

use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use domain::decision_card::{
    decision_counter, decision_counts_line, decision_footer, decision_headline, decision_steps, plan_card_title, review_rows, DecisionKind, DecisionPage, DecisionPrimary, DecisionSecondary, DecisionStepKind, DECISION_CARD,
};
use domain::dock::{DockKind, DockRow, DockTint};
use domain::session_tree::{PlanQuestion, SessionChatRow};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, Entity, Focusable as _, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::Textarea,
    h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _,
};
use serde_json::{json, Value};

use eui_gpui::paint::markdown_selection;

use crate::icons::registry;
use crate::markdown::ImageCache;
use crate::plan_card as card;
use domain::plan_card::OptionRows;
use crate::session_chat::ChatText;

// ---------------------------------------------------------------------------
// Fold state (host view state per card id, never synced)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct DecisionBand {
    folded: HashSet<String>,
    /// A folded ask the person pressed: the band's front while it waits.
    front: Option<String>,
}

impl gpui::Global for DecisionBand {}

/// Whether the card `id` is folded.
pub(crate) fn is_folded(id: &str, cx: &App) -> bool {
    cx.try_global::<DecisionBand>().is_some_and(|band| band.folded.contains(id))
}

/// The fold glyph: the card folds to its one-row DockCard.
pub(crate) fn fold(id: &str, cx: &mut App) {
    let band = cx.default_global::<DecisionBand>();
    band.folded.insert(id.to_string());
    if band.front.as_deref() == Some(id) {
        band.front = None;
    }
    cx.refresh_windows();
}

/// A folded ask pressed (or a waiting target reaching it): THE front card,
/// unfolded.
pub(crate) fn bring_front(id: &str, cx: &mut App) {
    let band = cx.default_global::<DecisionBand>();
    band.folded.remove(id);
    band.front = Some(id.to_string());
    cx.refresh_windows();
}

/// The band's front ask among `asks` (dock order, oldest first): the one the
/// person brought to the front while it waits, else the newest; `None` when
/// that one is folded (every ask then shows as a folded DockCard).
pub(crate) fn open_front(asks: &[&str], cx: &App) -> Option<String> {
    let band = cx.try_global::<DecisionBand>();
    let front = band
        .and_then(|band| band.front.as_deref())
        .filter(|front| asks.contains(front))
        .or_else(|| asks.last().copied())?;
    (!is_folded(front, cx)).then(|| front.to_string())
}

// ---------------------------------------------------------------------------
// Arrivals while reading (#EXP-2974, decision-card.json)
// ---------------------------------------------------------------------------

/// THE collected row's id in the band (a banner DockCard).
pub(crate) const COLLECTED_ROW_ID: &str = "collected";

/// One open chat view's arrivals (never synced): the asks that landed while
/// its reader was off the tail.
pub(crate) struct BandArrivals {
    opened_at: i64,
    previous: Vec<String>,
    collected: Vec<String>,
}

impl BandArrivals {
    pub(crate) fn new(opened_at: i64) -> Self {
        Self { opened_at, previous: Vec::new(), collected: Vec::new() }
    }

    /// Settles the band's waiting `asks` (id, created at; oldest first) for
    /// this frame and returns the collected ones. The front stays the
    /// band's own ([`bring_front`]); a front that is collected was asked for
    /// (a link, Needs you, a press) and opens.
    pub(crate) fn settle(&mut self, asks: &[(String, i64)], following: bool, window: &Window, cx: &mut App) -> Vec<String> {
        let front = cx.try_global::<DecisionBand>().and_then(|band| band.front.clone());
        let ids: Vec<domain::decision_card::ArrivingAsk> =
            asks.iter().map(|(id, created_at)| domain::decision_card::ArrivingAsk { id, created_at: *created_at }).collect();
        // Asked for: the front names a card that is collected or lands now.
        let open = front.as_deref().filter(|id| self.collected.iter().any(|one| one == id) || !self.previous.iter().any(|one| one == id));
        let shown = front
            .as_deref()
            .filter(|id| asks.iter().any(|(one, _)| one == id))
            .or_else(|| asks.iter().rev().map(|(id, _)| id.as_str()).find(|id| !self.collected.iter().any(|one| one == id)));
        let editing = following && !self.collected.is_empty() && shown.is_some_and(|id| card::editing(id, window, cx));
        let next = domain::decision_card::decision_arrivals(domain::decision_card::DecisionArrivalsInput {
            asks: &ids,
            opened_at: self.opened_at,
            previous: &self.previous,
            collected: &self.collected,
            front: front.as_deref(),
            following,
            editing,
            open,
            review: false,
        });
        // Back at the tail with collected asks: the newest opens, or the
        // card being filled in stays.
        let released = following && self.collected.iter().any(|id| asks.iter().any(|(one, _)| one == id));
        if released && next.front != front {
            cx.default_global::<DecisionBand>().front = next.front;
        }
        self.previous = asks.iter().map(|(id, _)| id.clone()).collect();
        self.collected = next.collected;
        self.collected.clone()
    }

    /// The collected row was pressed: its newest ask is the front card.
    pub(crate) fn review(&mut self, cx: &mut App) {
        if let Some(newest) = std::mem::take(&mut self.collected).pop() {
            bring_front(&newest, cx);
        }
    }
}

/// THE collected row of `asks` (oldest first): a banner DockCard whose
/// `Review` ([`collected_review_button`]) opens the newest.
pub(crate) fn collected_dock_row(asks: &[&SessionChatRow], cx: &App) -> Option<DockRow> {
    let words: Vec<(DecisionKind, String)> = asks
        .iter()
        .map(|row| {
            let model = model_of(row, cx);
            (model.kind, model.title)
        })
        .collect();
    let row = domain::decision_card::collected_row(&words)?;
    Some(DockRow {
        id: COLLECTED_ROW_ID.to_string(),
        kind: DockKind::Banner,
        tint: DockTint::Warning,
        icon: row.icon,
        label: row.label,
        caption: None,
        meta: None,
        title: row.title,
        expandable: false,
        action: Some(DECISION_CARD.copy.review.clone()),
    })
}

/// The collected row's action, as every banner's.
pub(crate) fn collected_review_button(on_review: impl Fn(&mut App) + 'static) -> AnyElement {
    Button::new(SharedString::from(DECISION_CARD.test_ids.collected.clone()))
        .outline()
        .small()
        .cursor_pointer()
        .label(DECISION_CARD.copy.review.clone())
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            on_review(cx);
        })
        .into_any_element()
}

// ---------------------------------------------------------------------------
// The model off a row
// ---------------------------------------------------------------------------

/// A waiting `plan` / `question` row the band holds (an elicitation, a
/// dismissed or a decided card never).
pub(crate) fn is_band_ask(row: &SessionChatRow) -> bool {
    match row {
        SessionChatRow::Plan { decision, .. } => decision.is_none(),
        SessionChatRow::Question { answered, dismissed, elicitation, .. } => {
            !answered && *dismissed != Some(true) && elicitation.is_none()
        }
        _ => false,
    }
}

/// A card's model: its kind, its pages (#EXP-2294 `plan_pages`; a
/// question card = ONE page) and the questions they ask, in the row form.
pub(crate) struct DecisionModel {
    pub kind: DecisionKind,
    pub pages: Vec<DecisionPage>,
    pub questions: Vec<PlanQuestion>,
    /// #EXP-2327: the card's title ([`card_title`]: a plan's own `title`
    /// first, as web), the card's and the plan page's heading.
    pub title: String,
}

/// A question card as JSON: the synced card (its `text` / `textPictures`
/// included), else the card rebuilt from the row.
fn question_json(row: &SessionChatRow, cx: &App) -> Value {
    let synced = sync::Store::try_global(cx)
        .and_then(|store| store.collections().messages.read(cx).get(row.id()).and_then(|message| message.card.clone()))
        .filter(Value::is_object);
    if let Some(card) = synced {
        return card;
    }
    match row {
        SessionChatRow::Question { question, options, multi, custom, .. } => json!({
            "kind": "question",
            "question": question,
            "options": options.iter().map(|option| option.label.clone()).collect::<Vec<_>>(),
            "optionDescriptions": options.iter().map(|option| option.description.clone()).collect::<Vec<_>>(),
            "multi": multi,
            "custom": custom,
        }),
        _ => json!({}),
    }
}

/// A page's pictures appended to its text as embeds (the resolved
/// attachment once uploaded, else `upload:<label>`).
fn with_picture_embeds(mut page: DecisionPage, embeds: Vec<String>) -> DecisionPage {
    if !embeds.is_empty() {
        let mut blocks = page.text.take().into_iter().collect::<Vec<_>>();
        blocks.extend(embeds);
        page.text = Some(blocks.join("\n\n"));
    }
    page
}

fn picture_embed(label: &str, attachment_id: Option<&str>) -> String {
    match attachment_id {
        Some(id) => format!("![{label}](/api/attachments/{id})"),
        None => format!("![{label}](upload:{label})"),
    }
}

/// The model: a plan reads its row's pages and questions (#EXP-2296:
/// `planPages` / `planQuestions`, always set on the row; no client splits
/// `plan`); a question card = ONE page.
pub(crate) fn model_of(row: &SessionChatRow, cx: &App) -> DecisionModel {
    if let SessionChatRow::Plan { pages: row_pages, questions, title, .. } = row {
        let pages = domain::decision_card::titled_pages(
            row_pages
                .iter()
                .map(|page| {
                    let embeds = page.pictures.iter().map(|picture| picture_embed(&picture.label, picture.attachment_id.as_deref())).collect();
                    let decision_page = DecisionPage {
                        title: page.title.clone(),
                        text: page.text.clone(),
                        pictures: page.pictures.iter().map(|picture| picture.label.clone()).collect(),
                        surface: page.surface.as_ref().and_then(|surface| serde_json::to_value(surface).ok()),
                        question: page.question_id.as_ref().and_then(|id| questions.iter().find(|question| &question.id == id)).map(|question| {
                            domain::decision_card::DecisionPageQuestion { id: question.id.clone(), prompt: question.prompt.clone() }
                        }),
                    };
                    with_picture_embeds(decision_page, embeds)
                })
                .collect(),
        );
        let title = card_title(row, title.as_deref(), &pages);
        return DecisionModel { kind: DecisionKind::Plan, pages, questions: questions.clone(), title };
    }
    let card = question_json(row, cx);
    let pictures = card.get("pictures");
    let pages = domain::decision_card::titled_pages(
        domain::plan_card::plan_pages(&card)
            .iter()
            .map(|page| {
                let embeds = page.pictures.iter().map(|label| picture_embed(label, domain::plan_card::picture_for(pictures, Some(label)).as_deref())).collect();
                with_picture_embeds(DecisionPage::from(page), embeds)
            })
            .collect(),
    );
    let title = card_title(row, None, &pages);
    DecisionModel { kind: DecisionKind::Question, pages, questions: Vec::new(), title }
}

/// The card's title: `planCardTitle` for a plan (#EXP-2327: the card's own
/// `title`, else the first page's title, else the first page text's plain
/// line), the question's WHOLE prompt (#EXP-2326; [`decision_headline`]
/// makes it the open or folded headline).
pub(crate) fn card_title(row: &SessionChatRow, title: Option<&str>, pages: &[DecisionPage]) -> String {
    match row {
        SessionChatRow::Plan { .. } => plan_card_title(title, pages),
        SessionChatRow::Question { question, .. } => question.trim().to_string(),
        _ => String::new(),
    }
}

/// The muted caption: `Needs you · Plan` (`· <session>` for a child's ask).
fn caption_line(kind: DecisionKind, session_name: Option<&str>) -> String {
    format!("{}{}{}", DECISION_CARD.copy.needs_you, DECISION_CARD.copy.separator, list_caption(kind, session_name))
}

/// #EXP-2779: the caption in THE Needs you list: `Plan · <chat>` (the page
/// says Needs you; the age follows it, never truncated).
fn list_caption(kind: DecisionKind, session_name: Option<&str>) -> String {
    let copy = &DECISION_CARD.copy;
    let mut line = match kind {
        DecisionKind::Plan => copy.plan.clone(),
        DecisionKind::Question => copy.question.clone(),
    };
    if let Some(name) = session_name.filter(|name| !name.trim().is_empty()) {
        line.push_str(&copy.separator);
        line.push_str(name);
    }
    line
}

/// THE FOLDED decision card (dock.json #EXP-2293): `dock_rows`' ask row
/// repainted: no tint, the `Needs you · Plan` label, the plan's title, the
/// counts line as its meta.
pub(crate) fn fold_row(dock: &mut DockRow, row: &SessionChatRow, session_name: Option<&str>, cx: &App) {
    if !matches!(dock.kind, DockKind::Plan | DockKind::Question) {
        return;
    }
    let DecisionModel { kind, pages, title, .. } = model_of(row, cx);
    dock.tint = DockTint::Muted;
    dock.label = caption_line(kind, session_name);
    dock.caption = None;
    let title = decision_headline(kind, &title, true).text;
    if !title.is_empty() {
        dock.title = title;
    }
    let counts = decision_counts_line(&pages);
    dock.meta = (!counts.is_empty()).then_some(counts);
}

// ---------------------------------------------------------------------------
// Pieces shared with THE plan page
// ---------------------------------------------------------------------------

/// #EXP-2936: a card's plain text (a title, a prompt) selects like its
/// Markdown does; `id` is the text's own in its window.
pub(crate) fn selectable_text(id: String, text: &str, cx: &App) -> AnyElement {
    let text = SharedString::from(text.to_string());
    let styled = gpui::StyledText::new(text.clone());
    let layout = styled.layout().clone();
    let unit = markdown_selection::SelectableUnit::new(id, styled.into_any_element(), layout, text, cx.theme().selection);
    div().w_full().min_w_0().cursor_text().child(unit).into_any_element()
}

/// #EXP-2936: a scrolling region's content: a drag to the region's edge
/// scrolls it only while content is cut off there.
pub(crate) fn scrolled(content: AnyElement) -> gpui::Div {
    let (enter, leave) = markdown_selection::overflow_viewport_markers();
    div().relative().w_full().min_w_0().child(enter).child(content).child(leave)
}

fn quiet_text(text: &str, cx: &App) -> gpui::Div {
    div().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(text.to_string()))
}

/// THE radio (`layout.radio`, a `$border.thick` ring; picked = the
/// foreground ring around the SOLID `layout.radioDot` dot) or THE checkbox.
fn leading_control(picked: bool, multi: bool, cx: &App) -> AnyElement {
    if multi {
        // a11y: named by the caller
        return crate::controls::checkbox("decision-check", picked.into(), false, cx).into_any_element();
    }
    let layout = &DECISION_CARD.layout;
    let theme = cx.theme();
    let ring = if picked { theme.foreground } else { theme.muted_foreground };
    div()
        .flex_shrink_0()
        .size(px(layout.radio))
        .rounded_full()
        .border_2()
        .border_color(ring)
        .flex()
        .items_center()
        .justify_center()
        .when(picked, |radio| radio.child(div().size(px(layout.radio_dot)).rounded_full().bg(theme.foreground)))
        .into_any_element()
}

/// One quiet option row (decision-card.json): the leading radio / checkbox,
/// the label, the description muted under it; the picked row fills
/// `$color.muted`. `on_pick` = `None` reads inert.
fn option_row(
    id: SharedString,
    label: &str,
    description: Option<&str>,
    picked: bool,
    multi: bool,
    on_pick: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    cx: &App,
) -> AnyElement {
    let layout = &DECISION_CARD.layout;
    let theme = cx.theme();
    let (muted_fill, foreground, hover) = (theme.muted, theme.foreground, theme.list_hover);
    h_flex()
        .id(id)
        .role(if multi { gpui::Role::CheckBox } else { gpui::Role::RadioButton })
        .aria_label(label.to_string())
        .w_full()
        .min_w_0()
        .gap_2()
        .items_center()
        .py(px(layout.option_row_padding[0]))
        .px(px(layout.option_row_padding[1]))
        .rounded(px(layout.option_row_radius))
        .when(picked, |row| row.bg(muted_fill))
        .child(leading_control(picked, multi, cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().text_color(foreground).child(SharedString::from(label.to_string())))
                .when_some(description.filter(|text| !text.trim().is_empty()), |column, text| column.child(quiet_text(text, cx))),
        )
        .when_some(on_pick, |row, on_pick| {
            row.cursor_pointer().when(!picked, |row| row.hover(move |style| style.bg(hover))).on_click(move |event, window, cx| {
                cx.stop_propagation();
                // #EXP-2936: a double click is one pick (its second click took it back).
                if event.click_count() > 1 {
                    return;
                }
                on_pick(window, cx);
            })
        })
        .into_any_element()
}

/// #EXP-2550 INLINE ANSWER FIELD (decision-card.json `$comment`): an answer
/// text field of a waiting card (a question's or a plan question's free
/// text, Review's notes), typed IN the card wherever it is drawn. AT REST
/// the option row's look: the `icons.edit` glyph muted, the typed text on one
/// truncated line or `placeholder` muted, test id `testIds.answerField`. A
/// click or keyboard focus (the row tracks the field's focus) EXPANDS it in
/// place to THE app textarea (`fieldMinLines`..`fieldMaxLines`, then it
/// scrolls) on the muted fill, its hairline the ring while focused, the
/// #EXP-2324 attach button bottom-right; the height animates over
/// `fieldExpandMs` ease-out only while it changes (gpui skips it under
/// reduce-motion). An EMPTY field collapses back on blur. Keys: Enter = a
/// newline, Mod+Enter = the step's primary ([`card::run_primary`]), Escape
/// = blur (the text stays).
pub(crate) fn answer_field(message_id: &str, key: &str, placeholder: &str, window: &Window, cx: &App) -> AnyElement {
    use gpui::{Animation, AnimationExt as _};
    let layout = &DECISION_CARD.layout;
    let theme = cx.theme();
    let (muted_fill, foreground, muted, hover, border, ring) =
        (theme.muted, theme.foreground, theme.muted_foreground, theme.list_hover, theme.border, theme.ring);
    let selector = format!("{}-{message_id}-{key}", DECISION_CARD.test_ids.answer_field);
    let Some(state) = card::field_state(message_id, key, cx) else {
        // The field is built on the next frame (`card::ensure`).
        return div().into_any_element();
    };
    let fold = card::field_open(message_id, key, cx);
    let text = state.read(cx).value().to_string();
    let (pad_y, pad_x) = (layout.option_row_padding[0], layout.option_row_padding[1]);
    // The text-sm line: the field's laid-out one, else the window's scaled.
    let line = state.read(cx).line_height().map(f32::from).unwrap_or_else(|| f32::from(window.line_height()) * 0.875);
    // The row's one line is the window's text-sm line (its own text style).
    let row_h = f32::from(window.line_height()) * 0.875 + pad_y * 2.;
    let lines = text.split('\n').count().clamp(layout.field_min_lines as usize, layout.field_max_lines as usize);
    let field_h = line * lines as f32 + pad_y * 2. + 2.;
    let duration = std::time::Duration::from_millis(layout.field_expand_ms);
    let animation_id = SharedString::from(format!("{selector}-{}", if fold.expanded { "expand" } else { "collapse" }));
    if !fold.expanded {
        let line_text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let row = h_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector({
                let selector = selector.clone();
                move || selector
            })
            .track_focus(&state.focus_handle(cx))
            .role(gpui::Role::TextInput)
            .aria_label(placeholder.to_string())
            .w_full()
            .min_w_0()
            .gap_2()
            .items_center()
            .py(px(pad_y))
            .px(px(pad_x))
            .rounded(px(layout.option_row_radius))
            .cursor_text()
            .hover(move |style| style.bg(hover))
            .child(Icon::new(registry::UI_EDIT).xsmall().flex_shrink_0().text_color(muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(if line_text.is_empty() { muted } else { foreground })
                    .child(SharedString::from(if line_text.is_empty() { placeholder.to_string() } else { line_text })),
            )
            .on_click({
                let (state, id, field) = (state.clone(), message_id.to_string(), key.to_string());
                move |_, window, cx| {
                    cx.stop_propagation();
                    card::expand_field(&id, &field, &state, window, cx);
                }
            });
        // Collapsing: the box shrinks from the field back to the row.
        return if fold.animating() {
            row.with_animation(animation_id, Animation::new(duration).with_easing(theme::motion::decelerate()), move |row, delta| {
                if delta < 1. { row.min_h(px(field_h + (row_h - field_h) * delta)) } else { row }
            })
            .into_any_element()
        } else {
            row.into_any_element()
        };
    }
    let focused = state.focus_handle(cx).is_focused(window);
    let (primary_id, field) = (message_id.to_string(), key.to_string());
    let box_ = h_flex()
        .id(SharedString::from(selector.clone()))
        .debug_selector({
            let selector = selector.clone();
            move || selector
        })
        .w_full()
        .min_w_0()
        .items_end()
        .gap_1()
        .py(px(pad_y))
        .pl(px(pad_x))
        .pr_1()
        .rounded(px(layout.option_row_radius))
        .border_1()
        .border_color(if focused { ring } else { border })
        .bg(muted_fill)
        .text_color(foreground)
        .overflow_hidden()
        .child(div().flex_1().min_w_0().child(Textarea::new(&state).appearance(false).w_full().text_sm().aria_label(placeholder.to_string())))
        .child(crate::answer_attachments::attach_button(message_id, key, cx))
        // Mod+Enter = the step's primary (never a newline); Escape = blur.
        .capture_action(move |action: &gpui_component::input::Enter, window, cx| {
            if action.secondary {
                cx.stop_propagation();
                card::run_primary(&primary_id, window, cx);
            }
        })
        .capture_action(|_: &gpui_component::input::Escape, window, cx| {
            cx.stop_propagation();
            window.blur(cx);
        });
    let box_ = crate::answer_attachments::pastes_files(box_, message_id, &field);
    if fold.animating() {
        box_.with_animation(animation_id, Animation::new(duration).with_easing(theme::motion::decelerate()), move |el, delta| {
            if delta < 1. { el.max_h(px(row_h + (field_h - row_h) * delta)) } else { el }
        })
        .into_any_element()
    } else {
        box_.into_any_element()
    }
}

/// A page's question block: the prompt (caption semibold), the quiet option
/// rows (plan-card's TILES once an option has a picture), the free-text row.
/// `key` = the draft key (the question id; [`card::QUESTION_KEY`] on a
/// question card); `picked` = the closed picks when `interactive` is false.
#[allow(clippy::too_many_arguments)] // one question's facts
pub(crate) fn question_block(
    message_id: &str,
    key: &str,
    prompt: Option<&str>,
    options: &[domain::session_tree::QuestionOption],
    multi: bool,
    custom: bool,
    interactive: bool,
    closed: Option<&[String]>,
    images: &Entity<ImageCache>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let layout = &DECISION_CARD.layout;
    let picked: Vec<String> = match closed {
        Some(closed) => closed.to_vec(),
        None => card::picks(message_id, key, cx),
    };
    let mut block = v_flex().w_full().min_w_0().gap(px(layout.option_gap));
    if let Some(prompt) = prompt.filter(|prompt| !prompt.trim().is_empty()) {
        block = block.child(
            div()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.theme().foreground)
                .child(selectable_text(format!("decision-{message_id}-{key}-prompt"), prompt, cx)),
        );
    }
    if card::option_rows(options) == OptionRows::Tiles {
        block = block.child(card::options_block(message_id, key, options, multi, &picked, interactive, images, cx));
    } else {
        let order: Rc<Vec<String>> = Rc::new(options.iter().map(|option| option.label.clone()).collect());
        for (index, option) in options.iter().enumerate() {
            let on_pick = interactive.then(|| {
                let (id, key, label, order) = (message_id.to_string(), key.to_string(), option.label.clone(), order.clone());
                Rc::new(move |window: &mut Window, cx: &mut App| card::pick(&id, &key, &label, multi, &order, window, cx))
                    as Rc<dyn Fn(&mut Window, &mut App)>
            });
            block = block.child(option_row(
                SharedString::from(format!("{}-{message_id}-{key}-{index}", DECISION_CARD.test_ids.option)),
                &option.label,
                option.description.as_deref(),
                picked.contains(&option.label),
                multi,
                on_pick,
                cx,
            ));
        }
    }
    // #EXP-2550: the free-text row is the card's own answer field.
    if interactive && custom {
        block = block.child(answer_field(message_id, key, &domain::plan_card::PLAN_CARD.copy.custom, window, cx));
    }
    // A closed card's free-text answer (not an option) reads as a line.
    if !interactive {
        let free: Vec<&str> = picked
            .iter()
            .filter(|pick| !options.iter().any(|option| option.label == **pick))
            .map(String::as_str)
            .collect();
        if !free.is_empty() {
            block = block.child(crate::steer_viewer::ask_resolved_line(Some(&free.join(&domain::plan_card::PLAN_CARD.answer_text.joiner)), false, cx));
        }
    }
    block.into_any_element()
}

/// The REVIEW step (plans only): `copy.review`, one compact row per question
/// (check / minus, the prompt over the answer or `copy.notAnswered`; a press
/// jumps to that page), then `copy.notes` = THE notes field (the decision's
/// feedback). `answers` = the draft's, or a decided card's.
pub(crate) fn review_block(
    message_id: &str,
    pages: &[DecisionPage],
    answers: &BTreeMap<String, Vec<String>>,
    notes: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let copy = &DECISION_CARD.copy;
    let theme = cx.theme();
    let (foreground, muted, border, hover) = (theme.foreground, theme.muted_foreground, theme.border, theme.list_hover);
    let rows = review_rows(pages, answers);
    let count = rows.len();
    let mut list = v_flex().w_full().min_w_0();
    for (index, row) in rows.into_iter().enumerate() {
        let answered = row.answer.is_some();
        let (id, step) = (message_id.to_string(), row.step);
        list = list.child(
            h_flex()
                .id(SharedString::from(format!("{}-{message_id}-{}", DECISION_CARD.test_ids.review_row, row.question_id)))
                .role(gpui::Role::Button)
                .aria_label(row.prompt.clone())
                .w_full()
                .min_w_0()
                .gap_3()
                .items_center()
                .px_2()
                .py_1p5()
                .rounded(px(DECISION_CARD.layout.option_row_radius))
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .when(index + 1 < count, |row| row.border_b_1().border_color(border))
                .child(
                    Icon::new(if answered { registry::UI_CHECK } else { registry::UI_MINUS })
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(if answered { foreground } else { muted }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().text_sm().text_color(foreground).child(SharedString::from(row.prompt.clone())))
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(SharedString::from(row.answer.unwrap_or_else(|| copy.not_answered.clone()))),
                        ),
                )
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    card::set_step(&id, step, cx);
                }),
        );
    }
    // #EXP-2550: THE notes are the card's own answer field.
    let notes = (notes && card::draft(message_id, cx).is_some_and(|draft| draft.feedback.is_some())).then(|| {
        v_flex()
            .id(SharedString::from(format!("{}-{message_id}", DECISION_CARD.test_ids.notes)))
            .w_full()
            .min_w_0()
            .gap_1p5()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(foreground).child(SharedString::from(copy.notes.clone())))
            .child(answer_field(message_id, crate::answer_attachments::NOTES_KEY, &copy.notes_placeholder, window, cx))
    });
    v_flex()
        .w_full()
        .min_w_0()
        .gap(px(DECISION_CARD.layout.gap))
        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(foreground).child(SharedString::from(copy.review.clone())))
        .when(count > 0, |column| column.child(list))
        .children(notes)
        .into_any_element()
}

/// THE page dots (`steps` > 1): `pageDot` circles `pageDotGap` apart in the
/// border colour, the current one a `pageDotCurrent` capsule in the
/// foreground; a press jumps to that step.
pub(crate) fn page_dots(message_id: &str, step: usize, steps: usize, cx: &App) -> Option<AnyElement> {
    if steps <= 1 {
        return None;
    }
    let layout = &DECISION_CARD.layout;
    let (border, foreground) = (cx.theme().border, cx.theme().foreground);
    let mut row = h_flex()
        .id(SharedString::from(format!("{}-{message_id}", DECISION_CARD.test_ids.dots)))
        .flex_shrink_0()
        .items_center()
        .gap(px(layout.page_dot_gap));
    for at in 0..steps {
        let current = at == step;
        let id = message_id.to_string();
        row = row.child(
            div()
                .id(SharedString::from(format!("{}-{message_id}-{at}", DECISION_CARD.test_ids.dots)))
                .role(gpui::Role::Button)
                .aria_label(format!("Page {} of {steps}", at + 1))
                .h(px(layout.page_dot))
                .w(px(if current { layout.page_dot_current } else { layout.page_dot }))
                .rounded_full()
                .bg(if current { foreground } else { border })
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    card::set_step(&id, at, cx);
                }),
        );
    }
    Some(row.into_any_element())
}

fn ghost_small(id: String, label: &str) -> Button {
    let selector = id.clone();
    Button::new(SharedString::from(id)).debug_selector(move || selector).ghost().small().cursor_pointer().label(label.to_string())
}

/// What a footer decides with.
pub(crate) struct FooterFacts<'a> {
    pub row: &'a SessionChatRow,
    /// The questions the pages ask (the model's).
    pub questions: &'a [PlanQuestion],
    pub kind: DecisionKind,
    pub step: usize,
    pub steps: usize,
    /// The reader may decide (else Back / dots / Next only).
    pub interactive: bool,
    /// #FEED-191: a decision taken on the plan page returns to the chat.
    pub on_tab: bool,
    /// #EXP-2779: the card is an entry of THE Needs you list.
    pub list: bool,
}

fn dismiss_button(message_id: &str) -> Button {
    let id = message_id.to_string();
    ghost_small(format!("{}-{message_id}", DECISION_CARD.test_ids.dismiss), &DECISION_CARD.copy.dismiss).on_click(move |_, _, cx| {
        cx.stop_propagation();
        crate::session_chat::dismiss_card(id.clone(), cx);
    })
}

/// THE footer (`decisionFooter`): Back + the secondary (ghost sm) leading,
/// the page dots centred, the primary trailing (Next, Approve ▾ fresh,
/// Send answer); `Answering…` while the answer is on its way.
pub(crate) fn footer(facts: FooterFacts, cx: &mut App) -> AnyElement {
    let row = facts.row;
    let message_id = row.id().to_string();
    let copy = &DECISION_CARD.copy;
    let ids = &DECISION_CARD.test_ids;
    if crate::session_chat::answering(&message_id, cx) {
        card::set_primary(&message_id, None, cx);
        return crate::session_chat::card_answering(cx);
    }
    // #EXP-2550 KEYS: what Mod+Enter in the card's fields does (= the
    // primary drawn below, when it may go).
    let mut primary: Option<Rc<dyn Fn(&mut Window, &mut App)>> = None;
    let model = decision_footer(facts.kind, facts.step as i64, facts.steps.max(1), facts.list);
    let mut leading = h_flex().flex_1().min_w_0().gap_1().items_center();
    if model.back {
        let (id, to) = (message_id.clone(), facts.step.saturating_sub(1));
        leading = leading.child(ghost_small(format!("{}-{message_id}", ids.back), &copy.back).on_click(move |_, _, cx| {
            cx.stop_propagation();
            card::set_step(&id, to, cx);
        }));
    }
    if facts.interactive && model.secondary == Some(DecisionSecondary::Dismiss) {
        leading = leading.child(dismiss_button(&message_id));
    }
    let mut trailing = h_flex().flex_1().min_w_0().justify_end().items_center();
    match model.primary {
        DecisionPrimary::Next => {
            let (id, to) = (message_id.clone(), facts.step + 1);
            primary = Some({
                let id = id.clone();
                Rc::new(move |_: &mut Window, cx: &mut App| card::set_step(&id, to, cx))
            });
            trailing = trailing.child(
                Button::new(SharedString::from(format!("{}-{message_id}", ids.next)))
                    .primary()
                    .small()
                    .cursor_pointer()
                    .label(copy.next.clone())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        card::set_step(&id, to, cx);
                    }),
            );
        }
        _ if !facts.interactive => {}
        DecisionPrimary::Approve => {
            let SessionChatRow::Plan { surface, session_id, .. } = row else {
                return div().into_any_element();
            };
            let questions: Rc<Vec<PlanQuestion>> = Rc::new(facts.questions.to_vec());
            let surface = surface.clone();
            let on_tab = facts.on_tab.then(|| session_id.clone());
            let decide = {
                let id = message_id.clone();
                Rc::new(move |decision: &str, fresh: bool, _: &mut Window, cx: &mut App| {
                    if let Some(session_id) = &on_tab {
                        crate::session_chat::decide_on_plan_tab(&id, session_id, cx);
                    }
                    card::send_plan(&id, decision, fresh, &questions, surface.as_ref(), cx);
                })
            };
            if model.secondary == Some(DecisionSecondary::RequestChanges) {
                let decide = decide.clone();
                leading = leading.child(ghost_small(format!("{}-{message_id}", ids.request_changes), &copy.request_changes).on_click(
                    move |_, window, cx| {
                        cx.stop_propagation();
                        decide("rejected", false, window, cx);
                    },
                ));
            }
            let answers = card::plan_answers(&message_id, facts.questions, cx);
            let blocked = card::approve_issue(facts.questions, &answers);
            let approve = decide.clone();
            let mut main = Button::new(SharedString::from(format!("{}-{message_id}", ids.approve)))
                .primary()
                .small()
                .cursor_pointer()
                .rounded_r_none()
                .icon(Icon::new(registry::UI_CHECK).xsmall())
                .label(copy.approve.clone())
                .disabled(blocked.is_some())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    approve("approved", false, window, cx);
                });
            if blocked.is_none() {
                let approve = decide.clone();
                primary = Some(Rc::new(move |window: &mut Window, cx: &mut App| approve("approved", false, window, cx)));
            }
            if let Some(issue) = blocked {
                main = main.tooltip(issue.copy().to_string());
            }
            use crate::controls::PointerMenuButtonExt as _;
            let fresh_label = copy.approve_fresh.clone();
            let fresh = decide.clone();
            let menu = Button::new(SharedString::from(format!("{}-{message_id}-fresh", ids.approve)))
                .primary()
                .small()
                .cursor_pointer()
                .rounded_l_none()
                .border_l_1()
                .border_color(cx.theme().primary_foreground.opacity(0.2))
                .icon(Icon::new(registry::UI_CHEVRON_DOWN).with_size(px(14.)))
                .tooltip(fresh_label.clone())
                .disabled(blocked.is_some())
                .pointer_menu(move |menu, _, _| {
                    let fresh = fresh.clone();
                    menu.item(crate::controls::pointer_label_item(fresh_label.clone(), false).on_click(move |_, window, cx| {
                        fresh("approved", true, window, cx);
                    }))
                })
                .anchor(gpui::Anchor::BottomRight);
            trailing = trailing.child(h_flex().items_center().child(main).child(menu));
        }
        DecisionPrimary::Answer => {
            let SessionChatRow::Question { options, multi, custom, .. } = row else {
                return div().into_any_element();
            };
            let labels = card::question_answer(
                &card::picks(&message_id, card::QUESTION_KEY, cx),
                &card::custom_text(&message_id, card::QUESTION_KEY, cx),
                *multi,
            );
            let blocked = card::question_issue(options, *multi, *custom, &labels).is_some();
            let row = row.clone();
            if !blocked {
                let row = row.clone();
                primary = Some(Rc::new(move |window: &mut Window, cx: &mut App| {
                    send_question(&row, window, cx);
                }));
            }
            trailing = trailing.child(
                Button::new(SharedString::from(format!("{}-{message_id}", ids.answer)))
                    .primary()
                    .small()
                    .cursor_pointer()
                    .label(copy.answer.clone())
                    .disabled(blocked)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        send_question(&row, window, cx);
                    }),
            );
        }
    }
    card::set_primary(&message_id, primary, cx);
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(leading)
        .children(page_dots(&message_id, facts.step, facts.steps, cx))
        .child(trailing)
        .into_any_element()
}

/// THE question card's Send answer (picks + typed text + the strip);
/// `false` = it may not go yet (`questionIssue`).
pub(crate) fn send_question(row: &SessionChatRow, window: &mut Window, cx: &mut App) -> bool {
    let SessionChatRow::Question { options, multi, custom, surface, .. } = row else {
        return false;
    };
    let _ = window;
    let id = row.id().to_string();
    let labels = card::question_answer(&card::picks(&id, card::QUESTION_KEY, cx), &card::custom_text(&id, card::QUESTION_KEY, cx), *multi);
    if card::question_issue(options, *multi, *custom, &labels).is_some() {
        return false;
    }
    let input = api::sessions::AnswerInput {
        message_id: id.clone(),
        answer: Some(labels.join(&domain::plan_card::PLAN_CARD.answer_text.joiner)),
        answers: Some(json!(labels)),
        surface_data: card::surface_data(&id, surface.as_ref(), cx),
        ..Default::default()
    };
    crate::answer_attachments::answer(input, cx);
    true
}

/// Builds what the card's form needs (the free-text fields, the notes, the
/// surface view).
pub(crate) fn prepare(row: &SessionChatRow, questions: &[PlanQuestion], window: &Window, cx: &mut App) {
    match row {
        SessionChatRow::Plan { id, surface, decision: None, .. } => card::ensure(
            id,
            card::Needs {
                custom: questions.iter().filter(|q| q.custom).map(|q| (q.id.clone(), !q.multi)).collect(),
                feedback: true,
                surface: surface.clone(),
            },
            window,
            cx,
        ),
        SessionChatRow::Question { id, custom, multi, surface, answered: false, .. } => card::ensure(
            id,
            card::Needs {
                custom: if *custom { vec![(card::QUESTION_KEY.to_string(), !multi)] } else { Vec::new() },
                feedback: false,
                surface: surface.clone(),
            },
            window,
            cx,
        ),
        _ => {}
    }
}

/// One page's question, off the row (the page names it by id).
pub(crate) fn page_question<'a>(questions: &'a [PlanQuestion], page: &DecisionPage) -> Option<&'a PlanQuestion> {
    let id = &page.question.as_ref()?.id;
    questions.iter().find(|question| question.id == *id)
}

/// The draft's answers of a plan (the decided card's own once decided).
pub(crate) fn plan_answers(row: &SessionChatRow, questions: &[PlanQuestion], cx: &App) -> BTreeMap<String, Vec<String>> {
    match row {
        SessionChatRow::Plan { decision: Some(_), answers, .. } => answers.clone().unwrap_or_default(),
        SessionChatRow::Plan { id, .. } => card::plan_answers(id, questions, cx),
        _ => BTreeMap::new(),
    }
}

// ---------------------------------------------------------------------------
// THE card
// ---------------------------------------------------------------------------

fn glyph_button(id: String, icon: crate::icons::ExpIcon, tooltip: &str, cx: &App) -> Button {
    crate::controls::ghost_icon_button(SharedString::from(id), Icon::new(icon).xsmall(), cx)
        .size(px(24.))
        .tooltip(tooltip.to_string())
        .accessibility_label(tooltip.to_string())
}

fn status_dot() -> gpui::Div {
    let warning: Hsla = theme::tokens::YELLOW.to_hsla();
    div().flex_shrink_0().size(px(DECISION_CARD.layout.status_dot)).rounded_full().bg(warning)
}

/// THE decision card, open: header (the status dot, the caption, the
/// counter, the open-full and fold glyphs; the title), the current step's
/// body (scrolling past `maxBodyFraction` of the window), the footer.
/// `answer` = the reader may decide (else it steps through, inert).
pub(crate) fn decision_card(
    row: &SessionChatRow,
    session_name: Option<&str>,
    text: &ChatText,
    answer: bool,
    images: &Entity<ImageCache>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    card_with(row, session_name, None, text, answer, images, window, cx)
}

/// #EXP-2779 (decision-card.json IN THE NEEDS YOU LIST): what the list adds
/// to THE card: its age, its team's mark in the dot's place, and where the
/// corner button goes (a plan: THE plan page; a question: its chat).
pub(crate) struct ListEntry {
    pub age: String,
    pub lead: Option<AnyElement>,
    pub open: Rc<dyn Fn(&mut Window, &mut App)>,
}

/// THE decision card as one entry of THE Needs you list.
pub(crate) fn list_card(
    row: &SessionChatRow,
    chat: &str,
    entry: ListEntry,
    text: &ChatText,
    images: &Entity<ImageCache>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    card_with(row, Some(chat), Some(entry), text, true, images, window, cx)
}

/// #EXP-2779: the list's entry whose card is not here (not synced yet, a
/// private mirror, a locked one): the caption, the digest's title, Dismiss.
pub(crate) fn list_shell(message_id: &str, kind: DecisionKind, title: &str, chat: &str, entry: ListEntry, cx: &mut App) -> AnyElement {
    let footer = if crate::session_chat::answering(message_id, cx) {
        crate::session_chat::card_answering(cx)
    } else {
        h_flex().child(dismiss_button(message_id)).into_any_element()
    };
    let title = div().w_full().min_w_0().text_sm().text_color(cx.theme().foreground).child(SharedString::from(title.to_string()));
    let caption = caption_row(message_id, kind, Some(chat), Some(entry), None, None, cx);
    card_shell(message_id, cx).child(v_flex().w_full().min_w_0().gap_0p5().child(caption).child(title)).child(footer).into_any_element()
}

/// The card's box: THE one gray card surface.
fn card_shell(message_id: &str, cx: &App) -> gpui::Stateful<gpui::Div> {
    let layout = &DECISION_CARD.layout;
    v_flex()
        .relative()
        .id(SharedString::from(format!("{}-{message_id}", DECISION_CARD.test_ids.card)))
        .w_full()
        .min_w_0()
        .p(px(layout.padding))
        .gap(px(layout.gap))
        .rounded(px(layout.radius))
        .border_1()
        .border_color(cx.theme().border)
        .bg(crate::dock::card_fill())
}

/// The header's caption row: the dot (the list: its team's mark), the
/// caption, the counter, the corner buttons.
fn caption_row(
    message_id: &str,
    kind: DecisionKind,
    session_name: Option<&str>,
    list: Option<ListEntry>,
    counter: Option<AnyElement>,
    // The band's plan: the plan page of its session.
    plan_session: Option<String>,
    cx: &App,
) -> gpui::Div {
    let (copy, ids, muted) = (&DECISION_CARD.copy, &DECISION_CARD.test_ids, cx.theme().muted_foreground);
    let in_list = list.is_some();
    let (age, lead, open) = match list {
        Some(ListEntry { age, lead, open }) => (Some(age), lead, Some(open)),
        None => (None, None, None),
    };
    let caption = if in_list { list_caption(kind, session_name) } else { caption_line(kind, session_name) };
    let (corner_id, glyph, label) = match kind {
        DecisionKind::Plan => (&ids.open_full, registry::UI_FULLSCREEN, &copy.open_full),
        DecisionKind::Question => (&ids.open_chat, registry::ACTION_CHAT, &copy.open_chat),
    };
    let open = open.or_else(|| {
        let (session_id, id) = (plan_session?, message_id.to_string());
        Some(Rc::new(move |window: &mut Window, cx: &mut App| crate::plan_page::open(&session_id, &id, window, cx)) as Rc<dyn Fn(&mut Window, &mut App)>)
    });
    let corner = open.map(|open| {
        glyph_button(format!("{corner_id}-{message_id}"), glyph, label, cx).on_click(move |_, window, cx| {
            cx.stop_propagation();
            open(window, cx);
        })
    });
    let fold_glyph = (!in_list).then(|| {
        let id = message_id.to_string();
        glyph_button(format!("{}-{message_id}", ids.fold), registry::UI_CHEVRON_DOWN, &copy.fold, cx).on_click(move |_, _, cx| {
            cx.stop_propagation();
            fold(&id, cx);
        })
    });
    h_flex()
        .w_full()
        .min_w_0()
        .h(px(24.))
        .gap(px(DECISION_CARD.layout.header_gap))
        .items_center()
        .child(lead.unwrap_or_else(|| status_dot().into_any_element()))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(muted)
                .child(div().min_w_0().truncate().child(SharedString::from(caption)))
                .children(age.map(|age| div().flex_shrink_0().whitespace_nowrap().child(SharedString::from(format!("{}{age}", copy.separator))))),
        )
        .children(counter)
        .children(corner)
        .children(fold_glyph)
}

#[allow(clippy::too_many_arguments)]
fn card_with(
    row: &SessionChatRow,
    session_name: Option<&str>,
    list: Option<ListEntry>,
    text: &ChatText,
    answer: bool,
    images: &Entity<ImageCache>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let message_id = row.id().to_string();
    let layout = &DECISION_CARD.layout;
    let ids = &DECISION_CARD.test_ids;
    let DecisionModel { kind, pages, questions, title } = model_of(row, cx);
    let steps = decision_steps(kind, &pages);
    let step = card::current_step(&message_id, cx).min(steps.len().saturating_sub(1));
    let interactive = answer && !crate::session_chat::answering(&message_id, cx);
    prepare(row, &questions, window, cx);
    let theme = cx.theme();
    let (foreground, muted) = (theme.foreground, theme.muted_foreground);

    // ── header ──
    let counter = decision_counter(step as i64, steps.len()).map(|counter| {
        div()
            .id(SharedString::from(format!("{}-{message_id}", ids.counter)))
            .flex_shrink_0()
            .text_xs()
            .text_color(muted)
            .child(SharedString::from(counter))
    });
    let plan_session = match row {
        SessionChatRow::Plan { session_id, .. } => Some(session_id.clone()),
        _ => None,
    };
    let in_list = list.is_some();
    let header = v_flex()
        .w_full()
        .min_w_0()
        .gap_0p5()
        .child(caption_row(&message_id, kind, session_name, list, counter.map(IntoElement::into_any_element), plan_session, cx))
        .child({
            // #EXP-2326 THE HEADLINE, open: the whole title wrapped (a
            // question's prompt as markdown) in its own scroll region capped
            // at `layout.maxTitleHeight`, so the body stays in the card.
            let headline = decision_headline(kind, &title, false);
            let content = if headline.markdown {
                let view = crate::session_chat::message_markdown(
                    SharedString::from(format!("decision-{message_id}-headline")),
                    &headline.text,
                    text,
                    images,
                );
                crate::steer_viewer::ask_body_text(cx).text_color(foreground).child(view).into_any_element()
            } else {
                div().w_full().min_w_0().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(foreground).child(selectable_text(format!("decision-{message_id}-title"), &headline.text, cx)).into_any_element()
            };
            div()
                .id(SharedString::from(format!("decision-headline-{message_id}")))
                .w_full()
                .min_w_0()
                .when_some(headline.max_height, |this, max| this.max_h(px(max)))
                .overflow_y_scroll()
                .child(scrolled(content))
        });

    // ── body: the current step ──
    let current = steps.get(step);
    let drop_field = interactive
        .then(|| {
            let current = current.map(|step| step.kind);
            let question = match (row, current) {
                (SessionChatRow::Question { .. }, _) => Some(card::QUESTION_KEY.to_string()),
                (_, Some(DecisionStepKind::Page)) => pages.get(step).and_then(|page| page_question(&questions, page)).map(|q| q.id.clone()),
                _ => None,
            };
            crate::answer_attachments::step_field(&message_id, question.as_deref(), current == Some(DecisionStepKind::Review), cx)
        });
    // #EXP-2740: while the card waits, a picture opens THE viewer with
    // Annotate (a drawing stages into the step's field).
    let open_image = {
        let (id, field, images) = (message_id.clone(), drop_field.clone().flatten(), images.clone());
        move |src: &str, window: &mut Window, cx: &mut App| {
            let url = crate::markdown::image_url::strip_query(src).to_string();
            let size = crate::markdown::attachment_natural_size(&url, cx);
            let target = crate::answer_attachments::annotate_target(&id, field.clone(), &url, interactive, cx);
            crate::image_preview::open_image_preview_with(url, String::new(), size, Some(images.clone()), target, window, cx);
        }
    };
    let open_image = std::rc::Rc::new(open_image);
    let mut body = v_flex().w_full().min_w_0().gap(px(layout.gap));
    match current.map(|step| step.kind) {
        Some(DecisionStepKind::Review) => {
            let answers = plan_answers(row, &questions, cx);
            body = body.child(review_block(&message_id, &pages, &answers, interactive, window, cx));
        }
        Some(DecisionStepKind::Page) => {
            let page = &pages[step];
            if let Some(page_title) = page.title.as_deref().filter(|page_title| page_title.trim() != title.trim()) {
                body = body.child(
                    div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(foreground).child(selectable_text(format!("decision-{message_id}-{step}-title"), page_title, cx)),
                );
            }
            match row {
                SessionChatRow::Plan { surface, .. } => {
                    if let Some(page_text) = page.text.as_deref() {
                        let open = open_image.clone();
                        let view = crate::session_chat::message_markdown(
                            SharedString::from(format!("decision-{message_id}-{step}")),
                            &card::strip_pending_uploads(page_text),
                            text,
                            images,
                        )
                        .on_open_image(move |src, window, cx| open(src, window, cx));
                        body = body.child(crate::steer_viewer::ask_body_text(cx).text_color(muted).child(view));
                    }
                    if step == 0 {
                        if let Some(surface) = surface {
                            body = body.child(card::surface_block(&message_id, surface, cx));
                        }
                    }
                    // #EXP-2374: the page's own view, live but never answered.
                    if let Some(raw) = page.surface.as_ref() {
                        body = body.children(card::page_surface_block(&message_id, step, raw, !interactive, window, cx));
                    }
                    if let Some(question) = page_question(&questions, page) {
                        body = body.child(question_block(
                            &message_id,
                            &question.id,
                            Some(&question.prompt),
                            &question.options,
                            question.multi,
                            question.custom,
                            interactive,
                            None,
                            images,
                            window,
                            cx,
                        ));
                    }
                }
                SessionChatRow::Question { options, multi, custom, surface, .. } => {
                    // The headline IS the whole question (#EXP-2326): never
                    // repeated here.
                    if let Some(page_text) = page.text.as_deref() {
                        let open = open_image.clone();
                        let view = crate::session_chat::message_markdown(
                            SharedString::from(format!("decision-{message_id}-text")),
                            &card::strip_pending_uploads(page_text),
                            text,
                            images,
                        )
                        .on_open_image(move |src, window, cx| open(src, window, cx));
                        body = body.child(crate::steer_viewer::ask_body_text(cx).text_color(muted).child(view));
                    }
                    if let Some(surface) = surface {
                        body = body.child(card::surface_block(&message_id, surface, cx));
                    }
                    body = body.child(question_block(&message_id, card::QUESTION_KEY, None, options, *multi, *custom, interactive, None, images, window, cx));
                }
                _ => {}
            }
        }
        None => {}
    }
    body = body.children(crate::sealed_files::card_refused_line(&message_id, cx));
    let max_body = f32::from(window.viewport_size().height) * layout.max_body_fraction;
    let body = div()
        .id(SharedString::from(format!("{}-{message_id}", ids.step)))
        .w_full()
        .min_w_0()
        .max_h(px(max_body))
        .overflow_y_scroll()
        .child(scrolled(body.into_any_element()));

    let footer = footer(FooterFacts { row, questions: &questions, kind, step, steps: steps.len(), interactive, on_tab: false, list: in_list }, cx);
    // #EXP-2324 ATTACH: THE strip between the body and the footer; a drop
    // on the card stages into the current step's field.
    let strip = crate::answer_attachments::strip(&message_id, cx);
    let (enter, leave) = markdown_selection::host_viewport_markers();
    let card = card_shell(&message_id, cx)
        // Over the composer it keeps the transcript under it still; in the
        // list the page scrolls through it.
        .when(!in_list, |card| card.occlude())
        .child(enter)
        .child(header)
        .child(body)
        .children(strip)
        .child(footer)
        .child(leave);
    match drop_field {
        Some(field) => crate::answer_attachments::drop_target(card, &message_id, field).into_any_element(),
        None => card.into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::session_tree::ChatPlanPage;

    fn plan(id: &str, decision: Option<&str>) -> SessionChatRow {
        SessionChatRow::Plan {
            id: id.into(),
            session_id: "s".into(),
            plan: "# Reduce cold start\n\n## Where we are\n740 ms.\n\n## The editor\nEager.".into(),
            questions: vec![PlanQuestion { id: "q1".into(), prompt: "Lazy-load it?".into(), multi: false, custom: true, options: Vec::new() }],
            pages: vec![
                ChatPlanPage::text(None, "# Reduce cold start"),
                ChatPlanPage::text(Some("Where we are"), "740 ms."),
                ChatPlanPage::text(Some("The editor"), "Eager."),
                ChatPlanPage::question("q1"),
            ],
            surface: None,
            decision: decision.map(str::to_string),
            fresh: false,
            answers: None,
            feedback: None,
            surface_data: None,
            withdrawn: None,
            withdrawn_reason: None,
            title: None,
        }
    }

    #[gpui::test]
    fn a_waiting_plan_is_the_bands_and_folds_quiet(cx: &mut gpui::TestAppContext) {
        assert!(is_band_ask(&plan("p", None)));
        assert!(!is_band_ask(&plan("p", Some("approved"))));
        let mut dock = domain::dock::dock_rows(&[domain::dock::DockSource::Plan {
            id: "p".into(),
            text: "# Reduce cold start".into(),
            session_name: None,
            questions: 1,
            created_at: 0,
        }])
        .remove(0);
        cx.update(|cx| fold_row(&mut dock, &plan("p", None), Some("Child"), cx));
        assert_eq!(dock.tint, DockTint::Muted);
        assert_eq!(dock.label, "Needs you · Plan · Child");
        assert_eq!(dock.title, "Reduce cold start");
        assert_eq!(dock.meta.as_deref(), Some("4 pages · 1 question"), "the h1 intro, two sections, the question");
    }

    /// #EXP-2374: a paged plan with a page view, a multi question and a
    /// declared picture no page shows (it joins the first page), plus one
    /// picture whose load fails.
    fn paged_card() -> serde_json::Value {
        let surface = json!({ "version": "1.0", "root": { "id": "s", "component": "Stack", "children": [
            { "id": "r1", "component": "Row", "props": { "title": "Pixel 6a", "subtitle": "Cold start 740 ms" }, "slots": { "trailing": { "id": "b1", "component": "Badge", "props": { "text": "Under target" } } } },
            { "id": "r2", "component": "Row", "props": { "title": "Galaxy A54", "subtitle": "Measuring" }, "slots": { "trailing": { "id": "b2", "component": "Badge", "props": { "text": "Running" } } } }
        ] } });
        json!({
            "kind": "plan",
            "title": "Lazy-load the markdown editor",
            "pictures": [
                { "label": "desktop-cold-start", "attachmentId": "00000000-0000-4000-8000-0000000000a1", "width": null, "height": null },
                { "label": "desktop-trace", "attachmentId": "00000000-0000-4000-8000-0000000000f2", "width": null, "height": null },
                { "label": "desktop-unshown", "attachmentId": "00000000-0000-4000-8000-0000000000a3", "width": null, "height": null },
            ],
            "pages": [
                { "title": "Where we are", "text": "Cold start is down to **740 ms** on the Pixel 6a, under the 800 ms target.", "pictures": ["desktop-cold-start", "desktop-trace"], "surface": surface, "question": null },
                { "title": "Devices", "text": "The Galaxy A54 run is still going.", "pictures": [], "question": {
                    "id": "q-devices", "prompt": "Which devices must pass before merge?", "multi": true, "custom": false, "options": [
                        { "label": "Pixel 6a", "description": "CI device", "picture": null },
                        { "label": "Galaxy A54", "description": "Slowest we support", "picture": null },
                        { "label": "iPhone 13", "description": null, "picture": null },
                    ] } },
            ],
            "surface": null, "decision": null, "fresh": null, "feedback": null, "answers": null, "surfaceData": null,
        })
    }

    fn seed_message(id: &str, card: serde_json::Value, cx: &mut App) -> SessionChatRow {
        use sync::collections::ShapeRow as _;
        let message = domain::rows::MessageRow {
            id: id.into(),
            conversation_id: "c".into(),
            session_id: "s".into(),
            author_kind: Some("agent".into()),
            card: Some(card),
            ..Default::default()
        };
        let row = domain::session_tree::ask_card_row(&message).expect("a plan row");
        if sync::Store::try_global(cx).is_none() {
            let store = sync::Store::open(cx, None, None);
            cx.set_global(store);
        }
        let messages = sync::Store::global(cx).collections().messages.clone();
        messages.update(cx, |collection, cx| {
            collection.seed(message.key(), message);
            cx.notify();
        });
        row
    }

    #[gpui::test]
    fn a_page_carries_its_view_and_the_unshown_picture(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut card = paged_card();
            let view = card["pages"][0]["surface"].clone();
            card["pages"].as_array_mut().unwrap().push(json!({ "title": null, "text": null, "pictures": [], "surface": view, "question": null }));
            let row = seed_message("paged", card, cx);
            let model = model_of(&row, cx);
            assert_eq!(model.pages.len(), 3, "a page holding only a view keeps its step");
            assert!(model.pages[2].surface.is_some() && model.pages[2].text.is_none());
            assert!(model.pages[0].surface.is_some(), "the page view rides its page");
            assert!(model.pages[1].surface.is_none());
            let text = model.pages[0].text.as_deref().unwrap_or_default();
            assert!(text.contains("](/api/attachments/00000000-0000-4000-8000-0000000000a3)"), "the unshown picture joins the first page: {text}");
            assert!(model.questions[0].multi);
        });
    }

    /// #EXP-2374 pictures: the band card and THE plan page HEADLESS (page 1:
    /// its view, the mosaic with a failed and an unshown picture; page 2: a
    /// multi question with two ticks). Run with
    /// `EXP_PLAN_SHOTS=/tmp/plan cargo test -p ui -- --ignored plan_pages_gallery --nocapture`.
    #[test]
    #[ignore]
    fn plan_pages_gallery() {
        use gpui::{size, AppContext as _, HeadlessAppContext, Render};
        let dir = std::env::var("EXP_PLAN_SHOTS").expect("EXP_PLAN_SHOTS = the output folder");

        struct Shot {
            id: String,
            state: crate::plan_page::PlanPageState,
            images: Entity<ImageCache>,
        }
        impl Render for Shot {
            fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                let message = sync::Store::global(cx).collections().messages.read(cx).get(&self.id).cloned().expect("seeded");
                let row = domain::session_tree::ask_card_row(&message).expect("a plan row");
                let text = ChatText::default();
                let card = crate::dock::sheet_host(|| decision_card(&row, None, &text, true, &self.images, window, cx));
                let page = crate::plan_page::plan_page(
                    crate::plan_page::PlanPageProps { row: &row, text: &text, images: &self.images, state: &self.state, answer: true },
                    window,
                    cx,
                );
                h_flex()
                    .size_full()
                    .items_start()
                    .gap_4()
                    .p_4()
                    .bg(cx.theme().background)
                    .child(div().w(px(560.)).flex_shrink_0().child(card))
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .rounded(px(16.))
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(crate::dock::card_fill())
                            .overflow_hidden()
                            .child(page),
                    )
            }
        }

        let mut cx = HeadlessAppContext::with_platform(
            crate::test_text_system(),
            std::sync::Arc::new(gpui_component_assets::Assets),
            gpui_platform::current_headless_renderer,
        );
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        for (name, step, picks) in [("page-view-and-pictures", 0usize, &[][..]), ("multi-question", 1, &["Pixel 6a", "Galaxy A54"][..])] {
            let id = format!("gallery-{name}");
            cx.update(|cx| {
                seed_message(&id, paged_card(), cx);
                card::seed_draft(&id, step, &[("q-devices", picks)], cx);
            });
            let window = cx
                .open_window(size(px(1480.), px(900.)), |_, cx| {
                    let images = cx.new(|_| {
                        // Two pictures land; `…f2` is never seeded, so its load fails.
                        let mut cache = ImageCache::new(None);
                        for (id, from, to) in [("a1", [99, 102, 241], [236, 72, 153]), ("a3", [16, 185, 129], [59, 130, 246])] {
                            let bytes = crate::specimen_pictures::picture_png(from, to, 800, 500);
                            cache.insert_bytes(format!("/api/attachments/00000000-0000-4000-8000-0000000000{id}"), "image/png", bytes);
                        }
                        cache
                    });
                    cx.new(|_| Shot { id: id.clone(), state: Default::default(), images })
                })
                .expect("a headless window");
            for _ in 0..6 {
                cx.update_window(window.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })
                .expect("a frame draws");
                cx.run_until_parked();
            }
            let shot = cx.capture_screenshot(window.into()).expect("a capture");
            shot.save(format!("{dir}/desktop-{name}.png")).expect("saved");
            eprintln!("{name}");
        }
        // The headless app's leak check would fail the views still alive.
        std::mem::forget(cx);
    }

    /// #EXP-2974: reading collects; Review, a link and the tail open.
    #[gpui::test]
    fn arrivals_collect_while_reading(cx: &mut gpui::TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let asks = |ids: &[&str]| -> Vec<(String, i64)> { ids.iter().map(|id| (id.to_string(), 2_000)).collect() };
            let mut band = BandArrivals::new(1_000);
            assert!(band.settle(&asks(&["a"]), true, window, cx).is_empty());
            assert_eq!(band.settle(&asks(&["a", "b"]), false, window, cx), ["b"]);
            assert_eq!(band.settle(&asks(&["a", "b", "c"]), false, window, cx), ["b", "c"]);
            // A link to a collected ask opens that one.
            bring_front("b", cx);
            assert_eq!(band.settle(&asks(&["a", "b", "c"]), false, window, cx), ["c"]);
            assert_eq!(open_front(&["a", "b"], cx).as_deref(), Some("b"));
            // Review opens the newest.
            band.review(cx);
            assert!(band.settle(&asks(&["a", "b", "c"]), false, window, cx).is_empty());
            assert_eq!(open_front(&["a", "b", "c"], cx).as_deref(), Some("c"));
            // Back at the tail: the newest opens.
            assert_eq!(band.settle(&asks(&["a", "b", "c", "d"]), false, window, cx), ["d"]);
            assert!(band.settle(&asks(&["a", "b", "c", "d"]), true, window, cx).is_empty());
            assert_eq!(open_front(&["a", "b", "c", "d"], cx).as_deref(), Some("d"));
            // A card being filled in keeps its place.
            assert_eq!(band.settle(&asks(&["a", "b", "c", "d", "e"]), false, window, cx), ["e"]);
            card::seed_draft("d", 0, &[(card::QUESTION_KEY, &["Yes"])], cx);
            assert!(band.settle(&asks(&["a", "b", "c", "d", "e"]), true, window, cx).is_empty());
            assert_eq!(open_front(&["a", "b", "c", "d", "e"], cx).as_deref(), Some("d"));
        });
    }

    #[gpui::test]
    fn the_front_is_the_newest_unless_one_was_pressed(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            assert_eq!(open_front(&["a", "b"], cx).as_deref(), Some("b"));
            bring_front("a", cx);
            assert_eq!(open_front(&["a", "b"], cx).as_deref(), Some("a"));
            fold("a", cx);
            assert_eq!(open_front(&["a", "b"], cx).as_deref(), Some("b"), "folding the pressed one hands the front back");
            fold("b", cx);
            assert_eq!(open_front(&["a", "b"], cx), None, "a folded front = every ask folded");
            bring_front("b", cx);
            assert_eq!(open_front(&["a", "b"], cx).as_deref(), Some("b"));
        });
    }

    /// #EXP-2936: the card as the band draws it (`list` = as one entry of
    /// the Needs you page), under the window's selection layer; `wheels` =
    /// every wheel the window saw (the selection's auto-scroll sends them).
    struct SelectHost {
        id: String,
        list: bool,
        images: Entity<ImageCache>,
        wheels: Rc<std::cell::Cell<usize>>,
    }

    impl gpui::Render for SelectHost {
        fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
            let message = sync::Store::global(cx).collections().messages.read(cx).get(&self.id).cloned().expect("seeded");
            let row = domain::session_tree::ask_card_row(&message).expect("a card row");
            let text = ChatText::default();
            let card = if self.list {
                let entry = ListEntry { age: "1m".into(), lead: None, open: Rc::new(|_, _| {}) };
                list_card(&row, "Chat", entry, &text, &self.images, window, cx)
            } else {
                decision_card(&row, None, &text, true, &self.images, window, cx)
            };
            let wheels = self.wheels.clone();
            div()
                .size_full()
                .child(gpui_base::TextSelectionLayer)
                .child(div().id("page").size_full().overflow_y_scroll().child(v_flex().w(px(600.)).child(card).child(div().h(px(2000.)))))
                // Last: a wheel the text's own guard stopped never gets here.
                .child(gpui::canvas(|_, _, _| {}, move |_, _, window, _| {
                    window.on_mouse_event(move |_: &gpui::ScrollWheelEvent, phase, _, _| {
                        if phase.capture() {
                            wheels.set(wheels.get() + 1);
                        }
                    });
                }))
        }
    }

    fn select_frames(cx: &mut gpui::VisualTestContext) {
        for _ in 0..3 {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        }
    }

    /// The y of every text line (at x = 40) a press may select on.
    fn selectable_lines(cx: &mut gpui::VisualTestContext) -> Vec<f32> {
        (0..200)
            .map(|at| at as f32 * 4.)
            .filter(|y| {
                // Answered for the spot under the pointer only.
                let at = gpui::point(px(40.), px(*y));
                cx.simulate_mouse_move(at, None, gpui::Modifiers::default());
                cx.update(|window, cx| gpui_base::TextSelection::is_selectable_at(at, window, cx))
            })
            .collect()
    }

    /// `clicks` presses at (40, y), the pointer trembling 1 px while the
    /// button is held for 200 ms: the selected text.
    fn press_text(y: f32, clicks: usize, cx: &mut gpui::VisualTestContext) -> String {
        use gpui::{point, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent};
        let at = point(px(40.), px(y));
        for click_count in 1..=clicks {
            cx.simulate_event(MouseDownEvent { position: at, modifiers: Modifiers::default(), button: MouseButton::Left, click_count, first_mouse: false });
            cx.simulate_mouse_move(at + point(px(1.), px(0.)), Some(MouseButton::Left), Modifiers::default());
            cx.executor().advance_clock(std::time::Duration::from_millis(200));
            select_frames(cx);
            cx.simulate_event(MouseUpEvent { position: at, modifiers: Modifiers::default(), button: MouseButton::Left, click_count });
            select_frames(cx);
        }
        cx.update(|window, cx| gpui_base::TextSelection::selected_text(window, cx))
    }

    fn select_card(question: &str, text: &str) -> Value {
        json!({
            "kind": "question", "question": question, "text": text, "custom": false, "multi": false,
            "options": [{ "label": "Ship it", "description": null }, { "label": "Wait", "description": null }],
        })
    }

    /// #EXP-2936: a double click on a card's text scrolled it. A
    /// press, a double and a triple click select and never scroll; so does a
    /// short card on the Needs you page, whose page scrolled instead.
    #[gpui::test]
    fn selecting_a_cards_text_never_scrolls(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let long = (0..60).map(|n| format!("alpha{n} bravo{n} charlie{n}")).collect::<Vec<_>>().join("\n\n");
        for (list, body) in [(false, "Two short words."), (false, long.as_str()), (true, "Two short words."), (true, long.as_str())] {
            let id = format!("select-{list}-{}", body.len());
            cx.update(|cx| {
                seed_message(&id, select_card("Which release goes out?", body), cx);
            });
            let wheels = Rc::new(std::cell::Cell::new(0));
            let (_host, cx) = cx.add_window_view({
                let (id, wheels) = (id.clone(), wheels.clone());
                move |_, cx| SelectHost { id, list, images: gpui::AppContext::new(cx, |_| ImageCache::new(None)), wheels }
            });
            select_frames(cx);
            let lines = selectable_lines(cx);
            assert!(lines.len() > 4, "{id}: the card's text selects: {lines:?}");
            // The headline, the middle and the last visible line.
            for y in [lines[1], lines[lines.len() / 2], *lines.last().unwrap()] {
                let word = press_text(y, 2, cx);
                assert!(!word.trim().is_empty() && !word.trim().contains(' '), "{id} at {y}: a double click selects one word: {word:?}");
                assert_eq!(wheels.get(), 0, "{id} at {y}: a double click scrolled");
                let line = press_text(y, 3, cx);
                assert!(line.contains(' '), "{id} at {y}: a triple click selects the line: {line:?}");
                assert_eq!(wheels.get(), 0, "{id} at {y}: a triple click scrolled");
            }
        }
    }

    /// A drag that reaches the edge of a card's own scrolling text still
    /// scrolls it: the text below comes to the pointer.
    #[gpui::test]
    fn a_drag_to_the_edge_of_a_long_card_still_scrolls(cx: &mut gpui::TestAppContext) {
        use gpui::{point, Modifiers, MouseButton};
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            let long = (0..60).map(|n| format!("alpha{n} bravo{n} charlie{n}")).collect::<Vec<_>>().join("\n\n");
            seed_message("select-edge", select_card("Which release goes out?", &long), cx);
        });
        let wheels = Rc::new(std::cell::Cell::new(0));
        let (_host, cx) = cx.add_window_view({
            let wheels = wheels.clone();
            move |_, cx| SelectHost { id: "select-edge".into(), list: false, images: gpui::AppContext::new(cx, |_| ImageCache::new(None)), wheels }
        });
        select_frames(cx);
        let lines = selectable_lines(cx);
        let (middle, last) = (lines[lines.len() / 2], *lines.last().unwrap());
        cx.simulate_mouse_down(point(px(40.), px(middle)), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(point(px(40.), px(last)), Some(MouseButton::Left), Modifiers::default());
        for _ in 0..10 {
            cx.executor().advance_clock(std::time::Duration::from_millis(20));
            select_frames(cx);
        }
        cx.simulate_mouse_up(point(px(40.), px(last)), MouseButton::Left, Modifiers::default());
        assert!(wheels.get() > 0, "the drag at the text's edge scrolls it");
    }
}
