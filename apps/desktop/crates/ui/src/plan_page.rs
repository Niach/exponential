//! #EXP-1493 → #EXP-1662 THE PLAN IS A TAB (`fixtures/plan-page.json`, its
//! `$comment` is the spec; web `packages/ui/src/plan-page.tsx`, iOS ExpUI
//! `PlanPage.swift`, Android `ui/plan/PlanPage.kt`): the BODY of a chat's
//! plan tab, under the chat's own header + strip, on its ground, no page
//! header. #EXP-2293 (plan-page.json): the body is PAGED like THE decision
//! card ([`crate::decision_card`]): the header (title, counts line), THE
//! outline of the steps (wide) beside the page column (the step, the footer
//! Back · dots · Next / Request changes · Approve; no Stepper, #EXP-2301);
//! narrow = no outline, the Stepper collapsed. Any picture opens THE lightbox over
//! every picture of the plan ([`crate::image_preview::open_picture_gallery`]).
//!
//! [`open`] is every way in that names a plan (a Conversation row, a Needs you
//! row, the Dock sheet glyph); [`prime_session`] + [`screen_for_session`]
//! are an inbox row's and a push's. All of them land on the chat's tab
//! ([`crate::session_chat::request_chat_plan`]). #FEED-191: a decision taken
//! on the tab returns the chat to its Conversation, the ONE way back besides
//! the Conversation tab itself.

use std::cell::Cell;
use std::rc::Rc;

use domain::decision_card::{decision_counts_line, decision_steps, DecisionStep, DecisionStepKind, DECISION_CARD};
use domain::plan_page::{plan_blocks, PlanBlock, PLAN_PAGE};
use domain::rows::MessageRow;
use domain::session_tree::SessionChatRow;
use gpui::{
    canvas, div, img, prelude::FluentBuilder as _, px, relative, AnyElement, App, Entity, FontWeight,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window,
};
use gpui_component::{
    h_flex,
    scroll::{Scrollbar, ScrollbarAxis},
    v_flex, ActiveTheme as _,
};

use crate::image_preview::GalleryPicture;
use crate::markdown::{attachment_natural_size, ImageCache, ImageSlot};
use crate::navigation::Screen;
use crate::session_chat::ChatText;


// ---------------------------------------------------------------------------
// Ways in
// ---------------------------------------------------------------------------

/// The screen that shows `session_id`'s chat (its root's id too): the
/// viewer's own agent conversation = the agent's page, every other tree = its
/// chat screen (web: the deep link's redirect); `None` while unsynced.
fn chat_of(session_id: &str, cx: &App) -> Option<(String, Screen)> {
    let root_id = crate::session_data::session(session_id, cx)?.root_id_or_self().to_string();
    let screen = match crate::navigation::session_screen_for(&root_id, cx) {
        agent @ Screen::Agent { .. } => agent,
        _ => Screen::Chat { session_id: root_id.clone() },
    };
    Some((root_id, screen))
}

/// Opens the chat's plan tab on `message_id` (a plan card `session_id`
/// posted; a plan of another chat opens that chat on it). Every way in
/// that names a plan calls this. A message that is not a plan card = the
/// session instead, like a session that has not synced.
pub(crate) fn open(session_id: &str, message_id: &str, window: &mut Window, cx: &mut App) {
    let not_a_plan = message_of(message_id, session_id, cx).is_some_and(|message| !is_plan_card(&message));
    match chat_of(session_id, cx).filter(|_| !not_a_plan) {
        Some((root_id, screen)) => {
            crate::session_chat::request_chat_plan(&root_id, message_id, cx);
            crate::navigation::navigate(window, cx, screen);
        }
        None => crate::session_chat::open_session_card(session_id, window, cx),
    }
}

/// What an inbox row / push naming `session_id` opens (plan-page.json WAYS
/// IN): its chat while the session waits on its own plan
/// ([`domain::plan_page::plan_page_for`]), else the session's screen
/// ([`crate::navigation::session_screen_for`]). The caller pairs it with
/// [`prime_session`] when it navigates.
pub(crate) fn screen_for_session(session_id: &str, cx: &App) -> Screen {
    waiting_plan_of(session_id, cx)
        .and_then(|_| chat_of(session_id, cx))
        .map_or_else(|| crate::navigation::session_screen_for(session_id, cx), |(_, screen)| screen)
}

/// Selects the plan tab on the plan `session_id` waits on, for the navigation
/// to [`screen_for_session`] that follows.
pub(crate) fn prime_session(session_id: &str, cx: &mut App) {
    if let Some(message_id) = waiting_plan_of(session_id, cx) {
        if let Some((root_id, _)) = chat_of(session_id, cx) {
            crate::session_chat::request_chat_plan(&root_id, &message_id, cx);
        }
    }
}

/// The plan `session_id` waits on (`planPageFor` over its synced messages,
/// else its conversation's digest).
pub(crate) fn waiting_plan_of(session_id: &str, cx: &App) -> Option<String> {
    let mut messages = crate::session_data::messages_of_session(session_id, cx).to_vec();
    if messages.is_empty() {
        messages = crate::session_data::digest_messages(cx, |id| id == session_id);
    }
    let candidates: Vec<domain::plan_page::PlanPageMessage> = messages
        .into_iter()
        .filter_map(|message| {
            Some(domain::plan_page::PlanPageMessage {
                created_at: message
                    .created_at
                    .as_deref()
                    .and_then(crate::inbox::parse_timestamp)
                    .map_or(0, |at| at.timestamp_millis()),
                card: message.card?,
                id: message.id,
                session_id: message.session_id,
                author_session_id: message.author_session_id,
            })
        })
        .collect();
    domain::plan_page::plan_page_for(session_id, &candidates).map(str::to_string)
}

/// A synced message by id, keyed to `session_id`.
fn message_of(id: &str, session_id: &str, cx: &App) -> Option<MessageRow> {
    let store = sync::Store::try_global(cx)?;
    let message = store.collections().messages.read(cx).get(id).cloned()?;
    Some(MessageRow { session_id: session_id.to_string(), ..message })
}

fn is_plan_card(message: &MessageRow) -> bool {
    message.card.as_ref().and_then(|card| card.get("kind")).and_then(|kind| kind.as_str()) == Some("plan")
}

// ---------------------------------------------------------------------------
// The pure document helpers (tested)
// ---------------------------------------------------------------------------

fn is_fence(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("```") || line.starts_with("~~~")
}

/// `![alt](src)` at the head of `text`: (alt, src, the rest).
fn picture_at(text: &str) -> Option<(&str, &str, &str)> {
    let rest = text.strip_prefix("![")?;
    let close = rest.find(']')?;
    let (alt, rest) = (&rest[..close], &rest[close + 1..]);
    let rest = rest.strip_prefix('(')?;
    let end = rest.find(|c: char| c == ')' || c.is_whitespace())?;
    if end == 0 || !rest[end..].starts_with(')') {
        return None;
    }
    Some((alt, &rest[..end], &rest[end + 1..]))
}

/// A picture-only line (`![alt](src)` alone on it).
fn picture_line(line: &str) -> Option<(String, String)> {
    let (alt, src, rest) = picture_at(line.trim())?;
    rest.trim().is_empty().then(|| (alt.to_string(), src.to_string()))
}

/// Every picture in a line, in order.
fn line_pictures(line: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = line[at..].find("![") {
        let start = at + found;
        match picture_at(&line[start..]) {
            Some((alt, src, rest)) => {
                out.push((alt.to_string(), src.to_string()));
                at = line.len() - rest.len();
            }
            None => at = start + 2,
        }
    }
    out
}

/// One piece of a prose block as the page paints it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    /// THE chat markdown.
    Text(String),
    /// A lone picture (its own line): the page's own tile, so a press opens
    /// THE lightbox over every picture.
    Picture { alt: String, src: String },
}

/// One document block in THE column: the full width, the block centred at
/// `max_width`. #EXP-1728: a flex item with `w_full` + `max_w` takes its
/// HEIGHT from its content laid out at the unclamped width (taffy), so a
/// long plan's wrapped paragraphs, tables and code painted taller than their
/// boxes and over the next block. The display-block column inside a
/// full-width item resolves its width first (`issue_detail::centered_column`,
/// EXP-179). Only #EXP-1728's height test paints it now (the page
/// column takes its own max width).
#[cfg(test)]
fn plan_column(element: AnyElement, max_width: f32) -> gpui::Div {
    div().flex_shrink_0().w_full().child(div().w_full().max_w(px(max_width)).mx_auto().min_w_0().child(element))
}

/// A `markdown` block split at its picture-only lines (outside a fence).
fn prose_pieces(text: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    let mut fenced = false;
    let flush = |lines: &mut Vec<&str>, out: &mut Vec<Piece>| {
        let joined = lines.join("\n");
        if !joined.trim().is_empty() {
            out.push(Piece::Text(joined.trim_matches('\n').to_string()));
        }
        lines.clear();
    };
    for line in text.split('\n') {
        if is_fence(line) {
            fenced = !fenced;
        } else if !fenced {
            if let Some((alt, src)) = picture_line(line) {
                flush(&mut lines, &mut out);
                out.push(Piece::Picture { alt, src });
                continue;
            }
        }
        lines.push(line);
    }
    flush(&mut lines, &mut out);
    out
}

/// The lightbox index of a pressed picture's `src` (a mosaic tile, a lone
/// picture or an INLINE one): its first place in [`document_pictures`].
fn picture_index(pictures: &[GalleryPicture], src: &str) -> usize {
    pictures.iter().position(|picture| picture.url == src).unwrap_or(0)
}

/// Every picture the document shows, in order (groups and inline; a fenced
/// code block shows none): THE lightbox's set.
fn document_pictures(blocks: &[PlanBlock]) -> Vec<GalleryPicture> {
    let mut out = Vec::new();
    for block in blocks {
        match block {
            PlanBlock::Pictures { pictures } => {
                out.extend(pictures.iter().map(|p| GalleryPicture { url: p.src.clone(), alt: p.alt.clone() }));
            }
            PlanBlock::Markdown { text } => {
                let mut fenced = false;
                for line in text.split('\n') {
                    if is_fence(line) {
                        fenced = !fenced;
                    } else if !fenced {
                        out.extend(line_pictures(line).into_iter().map(|(alt, url)| GalleryPicture { url, alt }));
                    }
                }
            }
            PlanBlock::Title { .. } | PlanBlock::Section { .. } => {}
        }
    }
    // #EXP-2322: a pending picture paints a placeholder, never a lightbox slide.
    out.retain(|picture| !picture.url.starts_with("upload:"));
    out
}

// ---------------------------------------------------------------------------
// The page
// ---------------------------------------------------------------------------

/// The body's own state, kept by its host: the document's scroll, the body's
/// measured width (#EXP-1786: the columns it holds) and the floating panel's
/// height (the document pads by it).
#[derive(Clone, Default)]
pub(crate) struct PlanPageState {
    pub scroll: ScrollHandle,
    width: Rc<Cell<f32>>,
}

/// A probe filling its parent that stores the parent's last painted
/// `measure` (width or height) and repaints when it changed.
fn probe(cell: Rc<Cell<f32>>, measure: fn(gpui::Bounds<gpui::Pixels>) -> f32) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let value = measure(bounds);
            if (cell.get() - value).abs() > 0.5 {
                cell.set(value);
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// What THE plan tab's body paints (the chat's and the styleguide's).
pub(crate) struct PlanPageProps<'a> {
    /// A `SessionChatRow::Plan`.
    pub row: &'a SessionChatRow,
    pub text: &'a ChatText,
    pub images: &'a Entity<ImageCache>,
    pub state: &'a PlanPageState,
    /// The reader may decide (a non-member reads).
    pub answer: bool,
}

/// The collapsed Stepper's line: THE genUI string `stepCompact`
/// (`Step {step} of {total} · {label}`).
fn collapsed_step(step: usize, steps: &[DecisionStep]) -> String {
    let label = steps.get(step).map(|step| step.label.as_str()).unwrap_or_default();
    let template = eui_core::strings::DEFAULT_STRINGS.get("stepCompact").map(String::as_str).unwrap_or("Step {step} of {total} · {label}");
    template.replace("{step}", &(step + 1).to_string()).replace("{total}", &steps.len().to_string()).replace("{label}", label)
}

/// THE Stepper collapsed (genUI `collapse: always`), narrow only: wide
/// reads the outline column instead (#EXP-2301).
fn stepper(message_id: &str, step: usize, steps: &[DecisionStep], cx: &App) -> AnyElement {
    div()
        .id(SharedString::from(format!("plan-stepper-{message_id}")))
        .w_full()
        .truncate()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(SharedString::from(collapsed_step(step, steps)))
        .into_any_element()
}

/// #EXP-2667: the footer's controls row (Back · dots · Next / Approve).
pub(crate) const PLAN_FOOTER_CONTROLS: &str = "plan-footer-controls";

/// THE plan page body (plan-page.json #EXP-2293): PAGED like the decision
/// card. The header (the plan's title over the counts line, `Needs you`
/// with the status dot leading it while it waits); wide = THE outline
/// column (one row per step, the current one barred) beside the page
/// column (the step, the footer Back · dots · Next / Request changes ·
/// Approve); narrow = no outline, the Stepper collapsed.
pub(crate) fn plan_page(props: PlanPageProps, window: &Window, cx: &mut App) -> AnyElement {
    let Some((message_id, _plan, facts)) = crate::session_chat::plan_facts(props.row) else {
        return div().into_any_element();
    };
    let row = props.row;
    let layout = &PLAN_PAGE.layout;
    let ids = &PLAN_PAGE.test_ids;
    let copy = &PLAN_PAGE.copy;
    let crate::decision_card::DecisionModel { kind, pages, questions, title: card_title } = crate::decision_card::model_of(row, cx);
    let steps = decision_steps(kind, &pages);
    let step = crate::plan_card::current_step(message_id, cx).min(steps.len().saturating_sub(1));
    let decided = facts.decision.is_some();
    let interactive = props.answer && !decided && !crate::session_chat::answering(message_id, cx);
    if decided {
        crate::plan_card::ensure_closed_surface(message_id, facts.surface, facts.surface_data, window, cx);
    } else {
        crate::decision_card::prepare(row, &questions, window, cx);
    }
    let theme = cx.theme();
    let (foreground, muted, muted_fill, border) = (theme.foreground, theme.muted_foreground, theme.muted, theme.border);
    // THE lightbox's set = every picture of every page, in page order
    // (#EXP-2374: a page's own and an unshown one included).
    let texts = pages.iter().filter_map(|page| page.text.as_deref()).collect::<Vec<_>>().join("\n\n");
    let blocks_all = plan_blocks(&texts);
    let pictures = Rc::new(document_pictures(&blocks_all));
    let measured = props.state.width.get();
    let width = if measured > 0. { measured } else { f32::from(window.viewport_size().width) };
    let wide = width >= layout.outline_width + layout.document_min_width;

    // ── the lightbox over every picture ──
    // #EXP-2740: while the plan waits, its pictures take Annotate; a
    // drawing stages into the current step's field.
    let drop_field = interactive
        .then(|| {
            let current = steps.get(step).map(|step| step.kind);
            let question = (current == Some(DecisionStepKind::Page))
                .then(|| pages.get(step).and_then(|page| crate::decision_card::page_question(&questions, page)).map(|q| q.id.clone()))
                .flatten();
            crate::answer_attachments::step_field(message_id, question.as_deref(), current == Some(DecisionStepKind::Review), cx)
        });
    let annotate: crate::image_preview::AnnotateHook = {
        let (id, field) = (message_id.to_string(), drop_field.clone().flatten());
        Rc::new(move |src: &str, cx: &App| crate::answer_attachments::annotate_target(&id, field.clone(), src, interactive, cx))
    };
    let open_picture: Rc<dyn Fn(&str, &mut Window, &mut App)> = {
        let (pictures, images) = (pictures.clone(), props.images.clone());
        Rc::new(move |src: &str, window: &mut Window, cx: &mut App| {
            let index = picture_index(&pictures, src);
            crate::image_preview::open_picture_gallery((*pictures).clone(), index, images.clone(), Some(annotate.clone()), window, cx);
        })
    };
    let open_picture = Some(open_picture);

    // ── the outline: one row per step ──
    let outline_column = wide.then(|| {
        let mut rows = v_flex().w_full().gap_0p5();
        for (at, item) in steps.iter().enumerate() {
            let active = at == step;
            let id = message_id.to_string();
            rows = rows.child(
                h_flex()
                    .id(SharedString::from(format!("{}-{at}", ids.outline_row)))
                    .role(gpui::Role::Button)
                    .aria_label(item.label.clone())
                    .w_full()
                    .min_w_0()
                    // #EXP-2627: a title wraps to two lines, never cut at one.
                    .min_h(px(layout.outline_row_height))
                    .py_1p5()
                    .items_center()
                    .gap_2()
                    .pr_2()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|row| row.bg(theme::tokens::glass::FILL_ACTIVE.to_hsla()))
                    .when(active, |row| row.bg(muted_fill))
                    .child(div().flex_shrink_0().w(px(layout.outline_active_bar)).self_stretch().rounded_full().when(active, |bar| bar.bg(foreground)))
                    // The step's number (web's outline; Review has none).
                    .child(div().flex_shrink_0().w(px(16.)).text_xs().text_color(muted).child(SharedString::from(match item.kind {
                        DecisionStepKind::Review => String::new(),
                        DecisionStepKind::Page => (at + 1).to_string(),
                    })))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .line_clamp(2)
                            .text_ellipsis()
                            .text_sm()
                            .line_height(relative(1.35))
                            .text_color(if active { foreground } else { muted })
                            .when(active, |label| label.font_weight(FontWeight::MEDIUM))
                            .child(SharedString::from(item.label.clone())),
                    )
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        crate::plan_card::set_step(&id, at, cx);
                    }),
            );
        }
        v_flex()
            .id(SharedString::from(ids.outline.clone()))
            .flex_shrink_0()
            .w(px(layout.outline_width))
            .h_full()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(border)
            .px_3()
            .py_5()
            .gap_2()
            .child(div().px_2().text_xs().text_color(muted).child(SharedString::from(copy.outline.clone())))
            .child(rows)
    });

    // ── the header ──
    let counts = decision_counts_line(&pages);
    // One muted caption line, as web: the dot, then `Needs you · counts`.
    let mut line = h_flex().gap_1p5().items_center().text_xs().text_color(muted);
    if !decided {
        line = line.child(div().flex_shrink_0().size(px(DECISION_CARD.layout.status_dot)).rounded_full().bg(theme::tokens::YELLOW.to_hsla()));
    }
    let caption = [(!decided).then(|| copy.needs_you.clone()), (!counts.is_empty()).then(|| counts.clone())]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(DECISION_CARD.copy.separator.as_str());
    if !caption.is_empty() {
        line = line.child(SharedString::from(caption));
    }
    let header = v_flex()
        .w_full()
        .gap_1()
        .child(
            div()
                .id(SharedString::from(format!("plan-title-{message_id}")))
                .w_full()
                .text_size(px(layout.title_size))
                .line_height(relative(1.25))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(foreground)
                .child(crate::decision_card::selectable_text(format!("plan-{message_id}-title"), &card_title, cx)),
        )
        .child(line);

    // ── the step ──
    let mut footer_question: Option<AnyElement> = None;
    let mut content = v_flex().w_full().min_w_0().gap(px(layout.block_gap));
    match steps.get(step).map(|step| step.kind) {
        Some(DecisionStepKind::Review) => {
            let answers = crate::decision_card::plan_answers(row, &questions, cx);
            content = content.child(crate::decision_card::review_block(message_id, &pages, &answers, interactive, window, cx));
            if let Some(decision) = facts.decision {
                content = content.child(crate::plan_card::closed_decision(&facts, decision, cx));
                // #EXP-2324: the decision's pictures and files, read-only.
                content = content.children(crate::answer_attachments::answered_files(message_id, props.text, props.images, cx));
            }
        }
        Some(DecisionStepKind::Page) => {
            let page = &pages[step];
            // Omitted when it IS the plan's title (the header's).
            if let Some(title) = page.title.as_deref().filter(|title| title.trim() != card_title.trim()) {
                content = content.child(
                    div()
                        .w_full()
                        .text_size(px(20.))
                        .line_height(relative(1.3))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(foreground)
                        .child(SharedString::from(title.to_string())),
                );
            }
            if let Some(text) = page.text.as_deref() {
                for (ix, block) in plan_blocks(text).iter().enumerate() {
                    content = content.child(page_block(message_id, step, ix, block, &props, open_picture.clone(), cx));
                }
            }
            if step == 0 {
                if let Some(surface) = facts.surface {
                    content = content.child(crate::plan_card::surface_block(message_id, surface, cx));
                }
            }
            // #EXP-2374: the page's own view in THE card surface frame.
            if let Some(raw) = page.surface.as_ref() {
                content = content.children(crate::plan_card::page_surface_block(message_id, step, raw, decided, window, cx));
            }
            // #EXP-2667: the page's question sits in THE pinned footer.
            if let Some(question) = crate::decision_card::page_question(&questions, page) {
                let closed = decided.then(|| facts.answers.and_then(|answers| answers.get(&question.id).cloned()).unwrap_or_default());
                footer_question = Some(crate::decision_card::question_block(
                    message_id,
                    &question.id,
                    Some(&question.prompt),
                    &question.options,
                    question.multi,
                    question.custom,
                    interactive,
                    closed.as_deref(),
                    props.images,
                    window,
                    cx,
                ).into_any_element());
            }
        }
        None => {}
    }
    content = content.children(crate::sealed_files::card_refused_line(message_id, cx));
    let footer = crate::decision_card::footer(
        crate::decision_card::FooterFacts { row, questions: &questions, kind, step, steps: steps.len(), interactive, on_tab: true, list: false },
        cx,
    );

    // ── the page column ──
    // #EXP-2771: wide = THE chat column inset by the work gutter, as the
    // chat's transcript; narrow keeps the phone column and padding.
    let pad = if wide { PLAN_PAGE.wide.gutter } else { layout.column_padding.phone };
    let column_width = if wide { crate::work_header::CHAT_COLUMN_W } else { layout.column_max_width };
    let column = v_flex()
        .w_full()
        .max_w(px(column_width))
        .min_w_0()
        .gap(px(layout.block_gap + 6.))
        .child(header)
        .when(!wide, |column| column.child(stepper(message_id, step, &steps, cx)))
        .child(content);
    let scroll = &props.state.scroll;
    let document = v_flex()
        .id(SharedString::from(ids.document.clone()))
        .size_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .items_center()
        .p(px(pad))
        .child(column);
    let document = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(document)
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .child(Scrollbar::new(scroll).axis(ScrollbarAxis::Vertical)),
        );
    // #EXP-2667: THE footer pinned under the scroll, a hairline over it
    // spanning the pane (as web, iOS, Android); its content = the page
    // column's width CENTRED under the step, its controls THE pinned foot
    // (never under the FAB): the page's question (at most `panel.maxHeightFraction`
    // of the pane, scrolling inside), THE attach strip (#EXP-2324), then
    // Back · dots · Next / Request changes · Approve.
    let strip = interactive.then(|| crate::answer_attachments::strip(message_id, cx)).flatten();
    let question_cap = f32::from(window.viewport_size().height) * PLAN_PAGE.panel.max_height_fraction;
    let footer_question = footer_question.map(|question| {
        v_flex()
            .id(SharedString::from(format!("plan-footer-question-{message_id}-{step}")))
            .w_full()
            .min_w_0()
            .max_h(px(question_cap))
            .overflow_y_scroll()
            .child(crate::decision_card::scrolled(question))
    });
    let foot = v_flex()
        .flex_shrink_0()
        .w_full()
        .items_center()
        .border_t_1()
        .border_color(border)
        .px(px(pad))
        .py_3()
        .child(
            v_flex()
                .w_full()
                .max_w(px(column_width))
                .min_w_0()
                .gap_3()
                .children(footer_question)
                .children(strip)
                // THE pinned foot: where the column runs into the FAB's
                // corner (a narrow pane), the controls end beside the circle.
                .child(
                    crate::assistant_fab::foot(format!("plan-footer-{message_id}"), px(0.), window, cx)
                        .child(div().w_full().min_w_0().debug_selector(|| PLAN_FOOTER_CONTROLS.into()).child(footer)),
                ),
        );
    // #EXP-2324 ATTACH: a drop on the page stages into the current step's
    // field (THE composer card's drop look on the document).
    let document = v_flex()
        .id(SharedString::from(format!("{}-{message_id}-drop", ids.page)))
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .border_1()
        .border_color(gpui::transparent_black())
        .child(document)
        .child(foot);
    let document = match drop_field {
        Some(field) => crate::answer_attachments::drop_target(document, message_id, field).into_any_element(),
        None => document.into_any_element(),
    };
    h_flex()
        .id(SharedString::from(format!("{}-{message_id}", ids.page)))
        .relative()
        .size_full()
        .min_h_0()
        .items_start()
        .child(probe(props.state.width.clone(), |bounds| f32::from(bounds.size.width)))
        .children(outline_column)
        .child(document)
        .into_any_element()
}

/// One block of a page's markdown: prose (lone pictures as their own tile),
/// a picture group as THE Mosaic.
fn page_block(
    message_id: &str,
    step: usize,
    ix: usize,
    block: &PlanBlock,
    props: &PlanPageProps,
    open_picture: Option<Rc<dyn Fn(&str, &mut Window, &mut App)>>,
    cx: &mut App,
) -> AnyElement {
    let layout = &PLAN_PAGE.layout;
    let key = format!("{message_id}-{step}-{ix}");
    match block {
        PlanBlock::Title { text } | PlanBlock::Section { title: text, .. } => {
            let heading = crate::session_chat::message_markdown(
                SharedString::from(format!("plan-page-{key}-h")),
                &format!("### {text}"),
                props.text,
                props.images,
            );
            crate::steer_viewer::ask_body_text(cx).child(heading).into_any_element()
        }
        PlanBlock::Pictures { pictures } => {
            let urls: Vec<String> = pictures.iter().map(|picture| picture.src.clone()).collect();
            let on_open = open_picture.map(|open| {
                Rc::new(move |index: usize, window: &mut Window, cx: &mut App| {
                    if let Some(url) = urls.get(index) {
                        open(url, window, cx);
                    }
                }) as crate::mosaic::OnMosaicOpen
            });
            crate::mosaic::mosaic(&key, pictures, Some(props.images), on_open, cx)
        }
        PlanBlock::Markdown { text } => {
            let mut prose = v_flex().w_full().min_w_0().gap(px(layout.block_gap));
            for (at, piece) in prose_pieces(text).into_iter().enumerate() {
                prose = prose.child(match piece {
                    Piece::Text(text) => {
                        let mut view = crate::session_chat::message_markdown(
                            SharedString::from(format!("plan-page-{key}-{at}")),
                            &crate::plan_card::strip_pending_uploads(&text),
                            props.text,
                            props.images,
                        );
                        // An inline picture (mid-sentence) opens THE plan
                        // lightbox too, never the lone image preview.
                        if let Some(open) = open_picture.clone() {
                            view = view.on_open_image(move |src, window, cx| open(src, window, cx));
                        }
                        crate::steer_viewer::ask_body_text(cx).child(view).into_any_element()
                    }
                    // #EXP-1947: a picture the source rule refuses is
                    // never fetched: the Markdown paints its link or alt.
                    Piece::Picture { alt, src } if !crate::image_actions::source_allowed(&src, cx) => {
                        let view = crate::session_chat::message_markdown(
                            SharedString::from(format!("plan-page-{key}-{at}")),
                            &format!("![{alt}]({src})"),
                            props.text,
                            props.images,
                        );
                        crate::steer_viewer::ask_body_text(cx).child(view).into_any_element()
                    }
                    Piece::Picture { alt, src } => lone_picture(&format!("{key}-{at}"), &alt, &src, props, open_picture.clone(), cx),
                });
            }
            prose.into_any_element()
        }
    }
}

/// A lone picture of the prose: the column's width at its own aspect (the
/// synced size, else the decoded one, else the Mosaic's), at most
/// `wide.pictureMaxHeight` tall and contained (#EXP-2771), the Mosaic's
/// radius + hairline over the muted fill; a press opens THE lightbox.
fn lone_picture(
    id: &str,
    alt: &str,
    src: &str,
    props: &PlanPageProps,
    open: Option<Rc<dyn Fn(&str, &mut Window, &mut App)>>,
    cx: &mut App,
) -> AnyElement {
    let spec = &PLAN_PAGE.mosaic;
    let slot = props.images.update(cx, |cache, cx| cache.slot(src, cx));
    let natural = attachment_natural_size(src, cx).or_else(|| match &slot {
        ImageSlot::Ready(image) => image.decoded_size().map(|(w, h)| (w as f32, h as f32)),
        _ => None,
    });
    let aspect = natural.filter(|(w, h)| *w > 0. && *h > 0.).map_or(spec.aspect, |(w, h)| w / h);
    let ready = crate::image_actions::slot_ready(&slot);
    // #EXP-2374: a load that failed = THE pending tile, failed words.
    let failed = matches!(slot, ImageSlot::Failed(_) | ImageSlot::Unrenderable);
    let picture = match slot {
        // #EXP-2771: never cropped.
        ImageSlot::Ready(image) => Some(img(image).absolute().inset_0().size_full().object_fit(ObjectFit::Contain).into_any_element()),
        _ => None,
    };
    let src = src.to_string();
    let menu_src = src.clone();
    let tile = div()
        .id(SharedString::from(format!("plan-picture-{id}")))
        .role(gpui::Role::Button)
        .aria_label(alt.to_string())
        .w_full()
        // #EXP-2771: never taller than `wide.pictureMaxHeight` (the box
        // narrows at the picture's own aspect).
        .max_w(px(PLAN_PAGE.wide.picture_max_height * aspect))
        .aspect_ratio(aspect)
        .overflow_hidden()
        .rounded(px(spec.radius))
        .border_1()
        .border_color(theme::tokens::glass::STROKE_ROW.to_hsla())
        .bg(cx.theme().muted)
        .relative()
        .cursor_pointer()
        .children(picture)
        .when(failed, |tile| tile.child(crate::mosaic::placeholder(&crate::mosaic::failed_words(alt), cx)))
        .tooltip({
            let alt = alt.to_string();
            move |window, cx| gpui_component::tooltip::Tooltip::new(alt.clone()).build(window, cx)
        })
        .when_some(open, move |tile, open| {
            tile.on_click(move |_, window, cx| {
                cx.stop_propagation();
                open(&src, window, cx);
            })
        });
    // #EXP-1947: a rendered plan picture answers THE image menu.
    crate::image_actions::attachment_menu_when(tile, ready, &menu_src, Some(props.images))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_page_picture_lines_parse() {
        assert_eq!(picture_line("  ![a b](/api/attachments/x)  "), Some(("a b".into(), "/api/attachments/x".into())));
        assert_eq!(picture_line("see ![a](/x)"), None);
        assert_eq!(picture_line("![a](/x) and more"), None);
        assert_eq!(picture_line("![a]( /x)"), None);
        assert_eq!(
            line_pictures("one ![a](/x) two ![b](/y) ![bad]("),
            vec![("a".into(), "/x".into()), ("b".into(), "/y".into())]
        );
    }

    #[test]
    fn plan_page_prose_splits_at_lone_pictures_outside_fences() {
        let pieces = prose_pieces("Intro\n\n![shot](/api/attachments/a)\n\nAfter\n```\n![code](/z)\n```");
        assert_eq!(
            pieces,
            vec![
                Piece::Text("Intro".into()),
                Piece::Picture { alt: "shot".into(), src: "/api/attachments/a".into() },
                Piece::Text("After\n```\n![code](/z)\n```".into()),
            ]
        );
    }

    /// THE lightbox's set = every picture in document order (groups, lone
    /// and inline ones; none from a fence, none pending).
    #[test]
    fn plan_page_document_pictures_follow_the_document() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/plan-page.json")).unwrap();
        let big = fixture["blockCases"].as_array().unwrap().iter().find(|case| case["name"] == "big").unwrap();
        let blocks = plan_blocks(big["markdown"].as_str().unwrap());
        let urls: Vec<String> = document_pictures(&blocks).into_iter().map(|picture| picture.url).collect();
        let expected: Vec<String> = ["a1", "a2", "a3", "a4", "a5", "a6", "a7"].iter().map(|id| format!("/api/attachments/{id}")).collect();
        assert_eq!(urls, expected);
    }

    /// #EXP-1493: an INLINE picture (mid-sentence) opens THE lightbox at
    /// its own document index, like a lone one.
    #[test]
    fn plan_page_inline_picture_opens_the_lightbox_at_its_index() {
        let blocks = plan_blocks("Intro\n\n![lone](/api/attachments/a)\n\nSee ![inline](/api/attachments/b) here.");
        let pictures = document_pictures(&blocks);
        assert_eq!(picture_index(&pictures, "/api/attachments/a"), 0);
        assert_eq!(picture_index(&pictures, "/api/attachments/b"), 1);
    }

    /// #EXP-1728: every plan block's box is as tall as its content at the
    /// column width (a long plan's blocks never paint over each other), at
    /// a wide window and after a resize that narrows the column.
    #[gpui::test]
    async fn plan_blocks_are_as_tall_as_their_content(cx: &mut gpui::TestAppContext) {
        use gpui::{size, Bounds, Pixels, Render, VisualTestContext};
        use std::cell::RefCell;

        const PIECES: [&str; 4] = [
            "Its primitives are quads, shadows, paths and glyph sprites from an atlas. So gpui is already \"one engine, drawn on the GPU\", and it now has iOS and web ports. **It has no Android port.**",
            "## 2. The three options",
            "| | A today | B shared scene | C shared renderer (vello) |\n|---|---|---|---|\n| Same look ×5 | by conformance (drifts, gets fixed) | by construction except anti-aliasing | pixel-identical |\n\n```\nA  TODAY: shared core, native everything\n   core -> 5 painters -> SwiftUI views / Compose nodes / DOM / gpui elements\n```\n\n**Is one engine faster than four native ones?** Our own benchmarks say the shared core is cheap and **the native toolkits are the cost**.",
            "## 3. The recommendation: B now, C where there is no platform to replay on",
        ];
        const PAD: f32 = 32.;
        const MAX: f32 = 720.;

        /// The plan document (`reference` = each block at a fixed width,
        /// the height its content takes).
        struct Doc {
            reference: bool,
            boxes: Rc<RefCell<Vec<Bounds<Pixels>>>>,
        }
        impl Render for Doc {
            fn render(&mut self, window: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let _span = tracing::trace_span!("render", view = "Doc").entered();
                let column_w = (f32::from(window.viewport_size().width) - 2. * PAD).min(MAX);
                let mut doc = v_flex().size_full().items_center().p(px(PAD)).gap(px(16.));
                for (at, piece) in PIECES.iter().enumerate() {
                    let view = crate::markdown::MarkdownView::new(format!("plan-height-{}-{at}", self.reference), *piece).chat(true).into_any_element();
                    doc = doc.child(if self.reference { div().flex_shrink_0().w(px(column_w)).child(view) } else { plan_column(view, MAX) });
                }
                let boxes = self.boxes.clone();
                doc.on_children_prepainted(move |bounds, _, _| *boxes.borrow_mut() = bounds)
            }
        }

        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let heights = |cx: &mut gpui::TestAppContext, reference: bool, width: f32| {
            let boxes = Rc::new(RefCell::new(Vec::new()));
            let held = boxes.clone();
            let (_doc, vcx) = cx.add_window_view(move |_, _| Doc { reference, boxes: held });
            let vcx: &mut VisualTestContext = vcx;
            let mut out = Vec::new();
            for w in [1400., width] {
                vcx.simulate_resize(size(px(w), px(900.)));
                for _ in 0..3 {
                    vcx.update(|window, cx| window.draw(cx).clear(cx));
                    vcx.run_until_parked();
                }
                out.push(boxes.borrow().iter().map(|b| f32::from(b.size.height)).collect::<Vec<_>>());
            }
            out
        };
        let reference = heights(cx, true, 560.);
        let plan = heights(cx, false, 560.);
        assert!(reference[1][0] > reference[0][0], "the narrow column wraps more: {reference:?}");
        assert_eq!(plan, reference, "each block's box = its content's height");
    }
}
