//! Session 58cb32df (#EXP-1373, `fixtures/chats.json`): the transcript's two
//! new rows on the IDE (the twins of web `packages/ui` surface-card +
//! transcript-divider, iOS / Android the same):
//!
//! * the DIVIDER ([`divider_row`]): a person's `/new` or `/compact` line =
//!   the centred glass pill `copy.dividers.<kind> · HH:mm` (icon `ui-clean`
//!   / `coding-compact`), never a bubble;
//! * the SURFACE CARD ([`surface_row`]): an agent's inline Exponential UI
//!   preview (`exponential_session_self {op: "show"}`), painted by THE plan
//!   card's surface painter ([`crate::plan_card::card_surface_view`], theme
//!   exponential, dark) in its own rounded glass frame, the column's width.
//!   It answers nothing: #EXP-2067 EVERY action event posts ONE person
//!   message with THE `action` card (`surface_action` over
//!   [`domain::chat_express::show_action_origin`], a `reply`'s text as the
//!   body; [`crate::chat_actions::send_surface_action`]). The Express
//!   blocks of an agent's text paint through the same host and frame
//!   ([`crate::express_view`]).
//!
//! ENTER (`surfaceCard.enter`, motion tokens only): a surface card that
//! ARRIVES while its chat is open (its id was not among the rows the screen
//! first synced, [`sync_rows`]) plays once: the frame fades in, rises and
//! settles its hairline from the primary glow to the normal stroke. History,
//! a reopen or a scroll never animates. gpui has no per-node opacity inside
//! a painted surface and no scale on a layout box, so the root's children
//! stagger and the frame's `fromScale` are not drawn here (the frame's fade
//! + rise + glow carry the entrance).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use eui_gpui::host::{ActionEvent, HostPlugin};
use eui_gpui::view::SurfaceView;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    div, px, AnyElement, App, Entity, EntityId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window,
};
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _};

use crate::controls::WebText as _;

use domain::chats::{DividerKind, CHATS};
use domain::session_tree::{CardSurface, SessionChatRow};

use crate::icons::registry;

// ---------------------------------------------------------------------------
// The divider
// ---------------------------------------------------------------------------

/// The divider's words: `<copy> · HH:mm` (the time dropped when unknown).
pub(crate) fn divider_label(kind: DividerKind, time: &str) -> String {
    if time.trim().is_empty() {
        kind.label().to_string()
    } else {
        format!("{} · {}", kind.label(), time.trim())
    }
}

/// THE divider pill, centred in the column.
pub(crate) fn divider_row(id: &str, kind: DividerKind, at: &str, cx: &App) -> AnyElement {
    divider_pill(id, kind, &crate::session_chat::clock(Some(at)), cx)
}

/// [`divider_row`] with the time already formatted (the styleguide's).
pub(crate) fn divider_pill(id: &str, kind: DividerKind, time: &str, cx: &App) -> AnyElement {
    transcript_pill(format!("{}-{id}", CHATS.test_ids.divider), kind.icon(), divider_label(kind, time), cx)
}

/// EXP-1459: THE locked row (sealed-content.json `placeholder`): the divider
/// pill with the lock concept and the reason's copy, no time.
pub(crate) fn locked_pill(id: &str, reason: domain::sealed::LockedReason, cx: &App) -> AnyElement {
    let placeholder = &*domain::sealed::PLACEHOLDER;
    transcript_pill(format!("sealed-locked-{id}"), &placeholder.icon, placeholder.text(reason).to_string(), cx)
}

/// The transcript's centred glass pill: a concept glyph + a muted xs label.
fn transcript_pill(test_id: String, icon: &str, label: String, cx: &App) -> AnyElement {
    use crate::surface::{glass_pill, PillMode, PillSize};
    let muted = cx.theme().muted_foreground;
    let icon = registry::concept_by_name(icon).unwrap_or(registry::UI_INFO);
    h_flex()
        .w_full()
        .justify_center()
        .child(
            glass_pill(SharedString::from(test_id), PillSize::Sm, PillMode::Readonly, cx)
                .child(Icon::new(icon).with_size(px(PillSize::Sm.glyph())).text_color(muted))
                .child(div().text_xs().text_color(muted).child(SharedString::from(label))),
        )
        .into_any_element()
}

/// #EXP-1772 (transcript-grouping.json MARKER): THE inline marker ×4, the
/// feed's `Context compacted` row: a centred muted label between two
/// hairlines, full width, never a bubble. A schedule or event firing the
/// agent answered, a PR or session status line, a system note, the
/// compaction. `on_press` (an event about a session, chat-row-action.json)
/// makes the label the button that opens it (`id` = its element id).
pub(crate) fn transcript_marker(
    id: SharedString,
    label: &str,
    on_press: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    cx: &App,
) -> AnyElement {
    use gpui::StatefulInteractiveElement as _;
    let theme = cx.theme();
    let (muted, foreground, border) = (theme.muted_foreground.opacity(0.7), theme.foreground, theme.border.opacity(0.6));
    let rule = || div().flex_1().min_w(px(8.)).h(px(1.)).bg(border);
    let text = SharedString::from(label.to_string());
    let label = match on_press {
        Some(on_press) => div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(text.clone())
            .min_w_0()
            .flex_shrink(1.)
            .truncate()
            .text_color(muted)
            .cursor_pointer()
            .rounded(px(theme::tokens::radius::SM))
            .hover(move |style| style.text_color(foreground))
            .active(|style| style.opacity(0.7))
            .child(text)
            .on_click(move |_, window, cx| on_press(window, cx))
            .into_any_element(),
        None => div().min_w_0().flex_shrink(1.).truncate().text_color(muted).child(text).into_any_element(),
    };
    h_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .items_center()
        .text_size(px(theme::tokens::transcript::TOOL_SIZE))
        .line_height(px(theme::tokens::transcript::TOOL_LINE_HEIGHT))
        .child(rule())
        .child(label)
        .child(rule())
        .into_any_element()
}

// ---------------------------------------------------------------------------
// The surface card
// ---------------------------------------------------------------------------

/// Where a chat surface's press comes from (chat-express.json `actionCases`).
#[derive(Clone, Debug)]
pub(crate) enum ActionSource {
    /// An exponential_show card (its message id): `show:<id>`, no block.
    Show(String),
    /// An Express block (its key), in a synced row (`message_id`) or a live
    /// feed row (`None`); the surface is the event's.
    Block { key: String, message_id: Option<String> },
}

impl ActionSource {
    fn origin(&self, event: &ActionEvent) -> domain::chat_express::ActionOrigin {
        match self {
            ActionSource::Show(message_id) => domain::chat_express::show_action_origin(message_id),
            ActionSource::Block { key, message_id } => domain::chat_express::ActionOrigin {
                surface_id: event.surface_id.clone(),
                block: Some(key.clone()),
                message_id: message_id.clone(),
            },
        }
    }
}

/// A chat surface's host: the plan card's sandbox ([`crate::plan_card::
/// CardSurfaceHost`]: media, urls, no pickers), plus the action rule: every
/// event posts into `session_id` (the transcript's session).
pub(crate) struct ActionHost {
    inner: crate::plan_card::CardSurfaceHost,
    session_id: String,
    source: ActionSource,
}

impl ActionHost {
    pub(crate) fn new(session_id: &str, source: ActionSource, cx: &App) -> Self {
        ActionHost { inner: crate::plan_card::CardSurfaceHost::for_session(session_id, cx), session_id: session_id.to_string(), source }
    }
}

impl HostPlugin for ActionHost {
    fn icon(&self, name: &str) -> Option<SharedString> {
        self.inner.icon(name)
    }

    fn on_action(&self, event: &ActionEvent, cx: &mut App) {
        crate::chat_actions::send_surface_action(&self.session_id, event, &self.source.origin(event), cx);
    }

    fn url_policy(&self) -> Option<eui_core::host::UrlPolicy> {
        self.inner.url_policy()
    }

    fn media_options(&self) -> eui_core::host::MediaOptions {
        self.inner.media_options()
    }

    fn media_files(&self, src: &str) -> Option<std::sync::Arc<dyn eui_gpui::host::AppFiles>> {
        self.inner.media_files(src)
    }

    fn media_request(&self, src: &str) -> Option<eui_core::host::MediaRequest> {
        self.inner.media_request(src)
    }

    fn open_url(&self, url: &str, cx: &mut App) {
        self.inner.open_url(url, cx)
    }

    fn text_links(&self, text: &str, cx: &App) -> Option<Vec<eui_core::host::TextLink>> {
        self.inner.text_links(text, cx)
    }

    // #VAPP-258: the Markdown host hooks pass through like the text links.
    fn image_size(&self, src: &str, cx: &App) -> Option<(f32, f32)> {
        self.inner.image_size(src, cx)
    }

    fn image_pressable(&self, cx: &App) -> bool {
        self.inner.image_pressable(cx)
    }

    fn on_image_press(&self, src: &str, window: &mut gpui::Window, cx: &mut App) {
        self.inner.on_image_press(src, window, cx)
    }

    fn attachment(&self, href: &str, cx: &App) -> Option<eui_gpui::host::MarkdownAttachment> {
        self.inner.attachment(href, cx)
    }

    // #EXP-1947: the source rule and THE image menu pass through.
    fn image_source(&self, src: &str, alt: &str) -> Option<eui_gpui::host::ImageSourceVerdict> {
        self.inner.image_source(src, alt)
    }

    fn image_failed(&self, src: &str, alt: &str) -> Option<eui_gpui::host::ImageFailed> {
        self.inner.image_failed(src, alt)
    }

    fn has_image_menu(&self, cx: &App) -> bool {
        self.inner.has_image_menu(cx)
    }

    fn image_menu(&self, target: eui_gpui::host::ImageTarget, picture: gpui::AnyElement, window: &mut gpui::Window, cx: &mut App) -> gpui::AnyElement {
        self.inner.image_menu(target, picture, window, cx)
    }

    fn markdown_options(&self, cx: &App) -> eui_gpui::host::MarkdownOptions {
        self.inner.markdown_options(cx)
    }

    fn markdown_options_for(&self, text: &str, cx: &App) -> eui_gpui::host::MarkdownOptions {
        self.inner.markdown_options_for(text, cx)
    }

    fn open_media_file(&self, path: &std::path::Path, cx: &mut App) {
        self.inner.open_media_file(path, cx)
    }

    fn pick_files(&self, request: &eui_gpui::host::FilePickRequest, cx: &mut App) -> bool {
        self.inner.pick_files(request, cx)
    }
}

/// The surface views by message id (built on the next frame, again when the
/// card's surface changes in place) and the live arrivals' start instants.
#[derive(Default)]
struct SurfaceCards {
    views: HashMap<String, Option<Entity<SurfaceView>>>,
    /// #FEED-292: the surface each view was (or is being) built from; a
    /// `replace` or a picture landing edits the card in place.
    built: HashMap<String, CardSurface>,
    building: HashSet<String>,
    /// Per screen view: the surface ids it has synced (first sync = history).
    seen: HashMap<EntityId, HashSet<String>>,
    arrivals: HashMap<String, Instant>,
    /// The arrivals whose children stagger was handed to their view.
    staggered: HashSet<String>,
}

impl gpui::Global for SurfaceCards {}

/// A transcript host calls this whenever its rows change: the FIRST call for
/// `screen` with rows records what is already there (history never animates); a
/// surface row that appears later is a live arrival and plays ENTER once.
pub(crate) fn sync_rows(screen: EntityId, rows: &[SessionChatRow], cx: &mut App) {
    let ids: Vec<&str> = rows
        .iter()
        .filter_map(|row| match row {
            SessionChatRow::Surface { id, .. } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let cards = cx.default_global::<SurfaceCards>();
    let first = !cards.seen.contains_key(&screen);
    // The rows still syncing: the first NON-EMPTY sync is the history.
    if first && rows.is_empty() {
        return;
    }
    let seen = cards.seen.entry(screen).or_default();
    let now = Instant::now();
    let mut fresh = Vec::new();
    for id in ids {
        if seen.insert(id.to_string()) && !first {
            fresh.push(id.to_string());
        }
    }
    for id in fresh {
        cards.arrivals.entry(id).or_insert(now);
    }
}

/// Build the view for `id` on the next frame (once per surface: the old view
/// paints until the rebuilt one lands).
fn ensure_view(id: &str, session_id: &str, surface: &CardSurface, window: &Window, cx: &mut App) {
    let cards = cx.default_global::<SurfaceCards>();
    if cards.built.get(id) == Some(surface) || !cards.building.insert(id.to_string()) {
        return;
    }
    cards.built.insert(id.to_string(), surface.clone());
    let (id, session_id, surface) = (id.to_string(), session_id.to_string(), surface.clone());
    window.defer(cx, move |window, cx| {
        let host = Rc::new(ActionHost::new(&session_id, ActionSource::Show(id.clone()), cx));
        let view = crate::plan_card::card_surface_view(&format!("surface-card-{id}"), &surface, host, window, cx);
        let cards = cx.default_global::<SurfaceCards>();
        cards.building.remove(&id);
        cards.views.insert(id, view);
        cx.refresh_windows();
    });
}

/// The ENTER spec's timings off the motion tokens.
fn token_duration(token: &str) -> Duration {
    match token {
        "fast" => theme::motion::FAST,
        "slow" => theme::motion::SLOW,
        _ => theme::motion::STANDARD,
    }
}

fn token_ease(token: &str) -> Box<dyn Fn(f32) -> f32> {
    match token {
        "standard" => Box::new(theme::motion::standard()),
        "accelerate" => Box::new(theme::motion::accelerate()),
        _ => Box::new(theme::motion::decelerate()),
    }
}

/// The frame's look mid-entrance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EnterLook {
    pub opacity: f32,
    /// px below its place.
    pub rise: f32,
    /// 0..1: the primary hairline's share.
    pub glow: f32,
    /// The frame's scale (gpui scales no box: the frame narrows about its
    /// centre to this share of the column).
    pub scale: f32,
}

/// The frame's look `elapsed` into its entrance (`surfaceCard.enter.frame`
/// + `glow`); `None` = settled. `reduced` (Reduce motion): a plain opacity
/// fade of the frame, no rise, scale or glow.
pub(crate) fn enter_frame(elapsed: Duration, reduced: bool) -> Option<EnterLook> {
    let enter = &CHATS.surface_card.enter;
    let frame_d = token_duration(&enter.frame.duration);
    let glow_d = if reduced { frame_d } else { token_duration(&enter.glow.duration) };
    if elapsed >= frame_d.max(glow_d) {
        return None;
    }
    let t = (elapsed.as_secs_f32() / frame_d.as_secs_f32()).min(1.);
    let e = token_ease(&enter.frame.ease)(t);
    let opacity = enter.frame.from_opacity + (1. - enter.frame.from_opacity) * e;
    if reduced {
        return Some(EnterLook { opacity, rise: 0., glow: 0., scale: 1. });
    }
    let rise = enter.frame.from_translate_y * (1. - e);
    let scale = enter.frame.from_scale + (1. - enter.frame.from_scale) * e;
    let g = (elapsed.as_secs_f32() / glow_d.as_secs_f32()).min(1.);
    let glow = 1. - token_ease(&enter.glow.ease)(g);
    Some(EnterLook { opacity, rise, glow, scale })
}

/// The surface ROOT's first-level children's entrance
/// (`surfaceCard.enter.children`): one by one after `startAfterMs`,
/// `staggerMs` apart (past `maxStaggered` they share the last delay), each
/// an opacity + `fromTranslateY` rise over its token duration. `None` when
/// the root has no children.
pub(crate) fn children_entrance(started: Instant, surface: &CardSurface) -> Option<eui_gpui::view::NodeEntrance> {
    let enter = &CHATS.surface_card.enter;
    let ids: Vec<String> = surface
        .root
        .get("children")?
        .as_array()?
        .iter()
        .filter_map(|child| child.get("id")?.as_str().map(str::to_string))
        .collect();
    if ids.is_empty() {
        return None;
    }
    let delays_ms = (0..ids.len()).map(|index| enter.child_delay_ms(index) as f32).collect();
    let easing = match enter.children.ease.as_str() {
        "standard" => theme::tokens::motion::ease::STANDARD,
        "accelerate" => theme::tokens::motion::ease::ACCELERATE,
        _ => theme::tokens::motion::ease::DECELERATE,
    };
    Some(eui_gpui::view::NodeEntrance {
        started,
        ids,
        from_opacity: enter.children.from_opacity,
        from_translate_y: enter.children.from_translate_y,
        duration_ms: token_duration(&enter.children.duration).as_secs_f32() * 1000.,
        easing,
        delays_ms,
    })
}

/// THE surface card: the title caption (none when untitled) over the
/// surface in its rounded glass frame.
pub(crate) fn surface_row(
    id: &str,
    session_id: &str,
    title: Option<&str>,
    surface: &CardSurface,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    if !surface.readable() {
        return unread_card(id, title, cx);
    }
    ensure_view(id, session_id, surface, window, cx);
    let reduced = theme::motion::reduce_motion();
    let cards = cx.default_global::<SurfaceCards>();
    let view = cards.views.get(id).cloned().flatten();
    let arrival = cards.arrivals.get(id).copied();
    // The root's children stagger in once the view exists (never under
    // Reduce motion), timed from the arrival like the frame.
    if let (Some(at), Some(view), false) = (arrival, view.as_ref(), reduced) {
        if cx.default_global::<SurfaceCards>().staggered.insert(id.to_string()) {
            let entrance = children_entrance(at, surface);
            view.update(cx, |view, cx| view.set_entrance(entrance, cx));
        }
    }
    let look = arrival.and_then(|at| enter_frame(at.elapsed(), reduced));
    if look.is_some() {
        window.request_animation_frame();
    } else if arrival.is_some() {
        cx.default_global::<SurfaceCards>().arrivals.remove(id);
    }
    let frame = surface_frame(id, title, view.map(|view| view.into_any_element()), look, cx);
    match crate::sealed_files::card_refused_line(id, cx) {
        Some(line) => v_flex().w_full().min_w_0().gap_1().child(frame).child(line).into_any_element(),
        None => frame,
    }
}

/// THE inline marker in the place of a card surface that is not A2UI 1.0
/// (plan-card.json `surfaceReadableCases`: a sealed card the server could not
/// rewrite).
pub(crate) fn unread_marker(id: &str, cx: &App) -> AnyElement {
    let label = &domain::chat_express::CHAT_EXPRESS.copy.block_failed;
    transcript_marker(SharedString::from(format!("surface-unread-{id}")), label, None, cx)
}

/// A surface card that cannot paint: its title caption over [`unread_marker`].
fn unread_card(id: &str, title: Option<&str>, cx: &App) -> AnyElement {
    v_flex()
        .id(SharedString::from(format!("{}-{id}", CHATS.test_ids.surface_card)))
        .w_full()
        .min_w_0()
        .gap(px(domain::plan_card::card().surface_label_gap))
        .children(title_caption(title, cx))
        .child(unread_marker(id, cx))
        .into_any_element()
}

/// The title = the plan card's surface caption (plan-card.json `card`: 2xs
/// medium muted, `surfaceLabelGap` ABOVE the frame) ×4; none when untitled.
fn title_caption(title: Option<&str>, cx: &App) -> Option<gpui::Div> {
    let title = title.map(str::trim).filter(|title| !title.is_empty())?;
    Some(
        div()
            .text_2xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().muted_foreground)
            .truncate()
            .child(SharedString::from(title.to_string())),
    )
}

/// The card's frame around `body` (`None` = the skeleton-height box until
/// the view exists); `look` = the ENTER state ([`enter_frame`]).
pub(crate) fn surface_frame(
    id: &str,
    title: Option<&str>,
    body: Option<AnyElement>,
    look: Option<EnterLook>,
    cx: &App,
) -> AnyElement {
    let card = domain::plan_card::card();
    let stroke = theme::tokens::glass::STROKE_CARD.to_hsla();
    let glow_from = CHATS.surface_card.enter.glow.from_opacity;
    let EnterLook { opacity, rise, glow, scale } = look.unwrap_or(EnterLook { opacity: 1., rise: 0., glow: 0., scale: 1. });
    let border = if glow > 0. {
        let primary = cx.theme().primary.opacity(glow_from);
        stroke.blend(primary.opacity(glow * glow_from))
    } else {
        stroke
    };
    v_flex()
        .id(SharedString::from(format!("{}-{id}", CHATS.test_ids.surface_card)))
        .relative()
        .top(px(rise))
        .mx_auto()
        .w(gpui::relative(scale))
        .opacity(opacity)
        .min_w_0()
        .gap(px(card.surface_label_gap))
        .children(title_caption(title, cx))
        .child(
            div()
                .w_full()
                .min_w_0()
                .p(px(card.surface_padding))
                .rounded(px(card.surface_radius))
                .border_1()
                .border_color(border)
                // THE card surface (N-12 ONE gray ×4), the bubbles' and cards' fill.
                .bg(crate::dock::card_fill())
                .overflow_hidden()
                .map(|frame| match body {
                    Some(body) => frame.child(body),
                    None => frame.min_h(px(48.)),
                }),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// The single-session feed: the conversation's cards beside the relay rows
// ---------------------------------------------------------------------------

/// A session card row's kind and whether it still waits (ask-dock.json
/// `sessionCards`: a plan with no decision, an unanswered question);
/// `None` for any other row.
fn card_kind(row: &SessionChatRow) -> Option<(domain::ask_dock::SessionCardKind, bool)> {
    use domain::ask_dock::SessionCardKind;
    match row {
        SessionChatRow::Plan { decision, .. } => Some((SessionCardKind::Plan, decision.is_none())),
        SessionChatRow::Question { answered, .. } => Some((SessionCardKind::Question, !answered)),
        SessionChatRow::Surface { .. } => Some((SessionCardKind::Surface, false)),
        _ => None,
    }
}

/// Where a session's conversation cards sit in its relay feed: THE rule ×4
/// (`domain::ask_dock::anchor_session_cards`, ask-dock.json `anchorCases`):
/// each card right after the SETTLED call that posted it (#FEED-231: the
/// call naming it, else paired newest back per call kind); a card with no
/// such call in the feed is `unanchored` (card order), painted at the
/// transcript's HEAD before its first row, a WAITING one at its TAIL after
/// the last row (#EXP-2087). `calls` = the feed's settled,
/// unfailed Exponential calls in feed order: (feed item id, display row,
/// the card id its preview names). Returns card INDICES into `cards`:
/// (anchors, head, tail). #FEED-327: `older` = older transcript can still
/// load; the cards it HOLDS (no call loaded yet, no longer waiting) are not
/// drawn at all, so they are simply not returned.
pub(crate) fn anchor_cards(
    calls: &[(u64, &str, Option<&str>)],
    cards: &[SessionChatRow],
    older: bool,
) -> (HashMap<u64, Vec<usize>>, Vec<usize>, Vec<usize>) {
    let (indices, kinds): (Vec<usize>, Vec<_>) = cards
        .iter()
        .enumerate()
        .filter_map(|(index, card)| card_kind(card).map(|(kind, waiting)| (index, (card.id(), kind, waiting))))
        .unzip();
    let (anchors, unanchored, tail, _held) = domain::ask_dock::anchor_session_cards(calls, &kinds, older);
    let back = |list: Vec<usize>| list.into_iter().map(|i| indices[i]).collect::<Vec<_>>();
    (anchors.into_iter().map(|(call, list)| (call, back(list))).collect(), back(unanchored), back(tail))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surface(id: &str) -> SessionChatRow {
        SessionChatRow::Surface {
            id: id.into(),
            session_id: "s".into(),
            title: None,
            surface: CardSurface { version: None, root: serde_json::json!({"id": "root"}), data: None, design_system: None },
        }
    }

    fn plan(id: &str) -> SessionChatRow {
        SessionChatRow::Plan {
            id: id.into(),
            session_id: "s".into(),
            plan: "p".into(),
            questions: Vec::new(),
            pages: vec![domain::session_tree::ChatPlanPage::text(None, "p")],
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

    /// Cards follow their posting calls newest back, per kind; one with no
    /// call left is unanchored (the head, before the first row).
    #[test]
    fn cards_anchor_to_their_calls_newest_back() {
        let calls = [(4, "session_self_show", None), (7, "session_self_plan", None), (9, "session_self_show", None)];
        let cards = [surface("a"), surface("b"), surface("c"), plan("p")];
        let (anchors, unanchored, tail) = anchor_cards(&calls, &cards, false);
        assert_eq!(anchors.get(&9), Some(&vec![2]));
        assert_eq!(anchors.get(&4), Some(&vec![1]));
        assert_eq!(anchors.get(&7), Some(&vec![3]));
        assert_eq!(unanchored, vec![0]);
        assert!(tail.is_empty());
        // #EXP-2087: with no call left the waiting plan is the tail's.
        let (anchors, unanchored, tail) = anchor_cards(&[], &cards, false);
        assert!(anchors.is_empty());
        assert_eq!(unanchored, vec![0, 1, 2]);
        assert_eq!(tail, vec![3]);
    }

    /// #FEED-327 HELD CARDS: while older transcript can still load, the
    /// answered cards whose call is not loaded are not drawn (no pile at the
    /// head); a waiting one keeps the tail.
    #[test]
    fn older_transcript_holds_the_callless_cards() {
        let calls = [(9, "show", Some("c"))];
        let cards = [surface("a"), surface("b"), plan("p"), surface("c")];
        let (anchors, head, tail) = anchor_cards(&calls, &cards, true);
        assert_eq!(anchors.get(&9), Some(&vec![3]));
        assert!(head.is_empty(), "held, never at the head");
        assert_eq!(tail, vec![2]);
        let (_, head, _) = anchor_cards(&calls, &cards, false);
        assert_eq!(head, vec![0, 1]);
    }

    /// #FEED-231: a show call naming its card anchors exactly it; edits of
    /// another card (the Assistant's status card) never shift the rest.
    #[test]
    fn a_named_call_anchors_its_own_card() {
        let calls = [(1, "show", Some("a")), (2, "show", Some("p")), (3, "show", Some("b")), (4, "show", Some("p"))];
        let cards = [surface("a"), plan("p"), surface("b")];
        let (anchors, unanchored, _) = anchor_cards(&calls, &cards, false);
        assert_eq!(anchors.get(&1), Some(&vec![0]));
        assert_eq!(anchors.get(&3), Some(&vec![2]));
        assert_eq!(anchors.get(&4), Some(&vec![1]));
        assert_eq!(anchors.get(&2), None);
        assert!(unanchored.is_empty());
    }

    #[test]
    fn the_divider_reads_the_copy_and_the_time() {
        assert_eq!(divider_label(DividerKind::New, "09:41"), "New conversation · 09:41");
        assert_eq!(divider_label(DividerKind::Compact, ""), "Conversation compacted");
    }

    /// ENTER starts at the fixture's `from` values and settles.
    #[test]
    fn the_enter_frame_starts_from_the_spec_and_settles() {
        let enter = &CHATS.surface_card.enter;
        let look = enter_frame(Duration::ZERO, false).unwrap();
        assert_eq!(look.opacity, enter.frame.from_opacity);
        assert_eq!(look.rise, enter.frame.from_translate_y);
        assert_eq!(look.scale, enter.frame.from_scale);
        assert_eq!(look.glow, 1.);
        assert!(enter_frame(Duration::from_secs(5), false).is_none());
        // Reduce motion: an opacity fade only.
        let reduced = enter_frame(Duration::ZERO, true).unwrap();
        assert_eq!((reduced.rise, reduced.glow, reduced.scale), (0., 0., 1.));
        assert_eq!(reduced.opacity, enter.frame.from_opacity);
    }

    /// The root's first-level children stagger: `startAfterMs`, then
    /// `staggerMs` apart, the last delay shared past `maxStaggered`.
    #[test]
    fn the_children_stagger_after_the_frame() {
        let enter = &CHATS.surface_card.enter;
        let children: Vec<serde_json::Value> = (0..10).map(|i| serde_json::json!({"id": format!("c{i}")})).collect();
        let surface = CardSurface { version: None, root: serde_json::json!({"id": "root", "children": children}), data: None, design_system: None };
        let entrance = children_entrance(Instant::now(), &surface).unwrap();
        assert_eq!(entrance.ids.len(), 10);
        assert_eq!(entrance.delays_ms[0], enter.children.start_after_ms as f32);
        assert_eq!(entrance.delays_ms[1] - entrance.delays_ms[0], enter.children.stagger_ms as f32);
        assert_eq!(entrance.delays_ms[9], entrance.delays_ms[enter.children.max_staggered - 1]);
        assert_eq!(entrance.from_translate_y, enter.children.from_translate_y);
        let leaf = CardSurface { version: None, root: serde_json::json!({"id": "root"}), data: None, design_system: None };
        assert!(children_entrance(Instant::now(), &leaf).is_none());
    }
}
