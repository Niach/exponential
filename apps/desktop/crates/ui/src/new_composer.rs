//! #EXP-2696 (`new-composer.json`, `domain::new_composer`): THE New
//! composer's desktop pieces, one for issues and chats behind the one New
//! button. The composer itself is [`crate::chat_screen::ChatScreenView`]
//! (Home hosts it INLINE, every other opener FLOATS it in
//! [`crate::composer_dialog`]); this module draws what the fixture adds:
//!
//! - the TOP ROW: THE genUI Tabs (Issue · agents · a divider · the online
//!   coding devices), or #EXP-2974 once they no longer fit the three fixed
//!   places Issue · the agent picker · the device picker
//!   ([`places_element`]); the `···` menu (Discard draft), then the team
//!   filter, expand and close on the right ([`top_row`]);
//! - the TEAM FILTER: THE genUI Select, multiple, subtle; All teams the
//!   default and the only checked row ([`team_filter_select`]);
//! - the BOTTOM ROW: the Selects in a quiet row UNDER the box, ellipsizing
//!   then scrolling behind a fade, cross-fading on a tab switch; `+` and
//!   send / Create stay in the box and never shrink ([`bottom_row`]);
//! - the DRAFT: the one `new:<userId>` row and the "Draft saved · Reopen"
//!   toast, no dot on the New button ([`draft_target`], [`draft_saved_toast`]).

use std::cell::RefCell;
use std::rc::Rc;

use domain::new_composer::{
    team_filter_pick, ComposerPlace, ComposerTab, ComposerTabKind, ComposerTabs, TeamFilter, ISSUE_TAB, NEW_COMPOSER,
};
use gpui::prelude::*;
use gpui::{div, px, AnyElement, AnimationExt as _, App, SharedString, Window};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, ActiveTheme as _, ElementExt as _, Icon};
use serde_json::{json, Value};

use crate::controls::WebControl as _;

/// THE Tabs' variant: genUI's `quiet` (no track, the soft fill slides).
pub(crate) const TABS_VARIANT: &str = "quiet";

/// A pick: a tab value, a team filter, a `···` row.
pub(crate) type OnNewPick = Rc<dyn Fn(String, &mut Window, &mut App)>;
/// A button press.
pub(crate) type OnNewPress = Rc<dyn Fn(&mut Window, &mut App)>;

/// The `···` menu's discard row value.
pub(crate) const DISCARD: &str = "discard";

/// A tab's glyph: Issue's concept, an agent's own icon (the Assistant: the
/// brand mark), a device's.
pub(crate) fn tab_icon(tab: &ComposerTab, agents: &[domain::rows::AgentDefRow], cx: &App) -> String {
    match tab.kind {
        ComposerTabKind::Issue => "nav-create-issue".to_string(),
        ComposerTabKind::Agent => {
            let agent = tab.target_id().and_then(|id| agents.iter().find(|agent| agent.id == id));
            match agent {
                Some(agent) if agent.is_assistant() => "brand-exponential".to_string(),
                Some(agent) => crate::icons::agent_icon_name(agent.icon.as_deref()).to_string(),
                None => "ui-agent-source".to_string(),
            }
        }
        ComposerTabKind::Device => tab.target_id().map_or("ui-device", |id| crate::launch_options::device_glyph_name(id, cx)).to_string(),
    }
}

/// An agent tab's colour (its stored `#rrggbb`, else the fixture default);
/// none for Issue, the Assistant (the brand mark) and devices.
pub(crate) fn tab_icon_color(tab: &ComposerTab, agents: &[domain::rows::AgentDefRow]) -> Option<String> {
    if tab.kind != ComposerTabKind::Agent {
        return None;
    }
    let agent = tab.target_id().and_then(|id| agents.iter().find(|agent| agent.id == id))?;
    if agent.is_assistant() {
        return None;
    }
    Some(agent.color.clone().unwrap_or_else(|| domain::session_tree::CHATS_LIST.agent_defaults.color.clone()))
}

/// The top row's tabs as ONE genUI Tabs (`quiet`): the catalog's divider
/// before the first device (`separatorBefore`), agents' glyphs in their
/// colour (`iconColor`), bound to `/tab`, so the indicator slides across
/// the whole row. Pure.
pub(crate) fn tabs_tree(tabs: &[ComposerTab], icon: &dyn Fn(&ComposerTab) -> String, color: &dyn Fn(&ComposerTab) -> Option<String>) -> Value {
    let headers: Vec<Value> = tabs
        .iter()
        .map(|tab| {
            let mut header = json!({"label": tab.label, "value": tab.value, "icon": icon(tab)});
            if let Some(color) = color(tab) {
                header["iconColor"] = json!(color);
            }
            if tab.separator_before {
                header["separatorBefore"] = json!(true);
            }
            header
        })
        .collect();
    json!({
        "id": NEW_COMPOSER.test_ids.tabs, "component": "Tabs",
        "props": {"tabs": headers, "value": {"@path": "/tab"}, "variant": TABS_VARIANT},
        "on": {"change": {"event": {"name": TABS_CHANGE}}},
        "style": {"flexShrink": 1, "minWidth": 0},
    })
}

/// #EXP-2696 (desktop): the quiet Tabs' header around its label (the
/// glyph, its gap, the insets) and the gap between two headers.
const TAB_CHROME_W: f32 = 50.;
const TAB_GAP_W: f32 = 4.;
/// The `···` button and its gap.
const MORE_W: f32 = 32.;

/// A label's shaped width at the Tabs' 14 px.
fn label_width(label: &str, window: &Window) -> f32 {
    shaped_width(label, window.text_style().font(), window)
}

fn shaped_width(label: &str, font: gpui::Font, window: &Window) -> f32 {
    let run = gpui::TextRun { len: label.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
    let text = window.text_system().shape_line(SharedString::from(label.to_string()), px(14.), &[run], None);
    f32::from(text.width).ceil()
}

/// What the painted row measured, for the next fit: the gap between two
/// headers, the divider's extra room, the row's own insets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FitMetrics {
    pub gap: f32,
    pub separator: f32,
    pub inset: f32,
}

impl Default for FitMetrics {
    fn default() -> Self {
        Self { gap: TAB_GAP_W, separator: 0., inset: 0. }
    }
}

/// #EXP-2974 (`composerRow` `fits`): every tab, at its natural width, fits
/// `room` beside `···`. Its place is always held back, so Discard draft
/// showing never regroups the row. Unmeasured (0) = it fits. Pure.
pub(crate) fn tabs_fit(tabs: &[ComposerTab], room: f32, width: &dyn Fn(&ComposerTab) -> f32, metrics: FitMetrics) -> bool {
    if room <= 0. {
        return true;
    }
    let divider = if tabs.iter().any(|tab| tab.separator_before) { metrics.separator } else { 0. };
    let used = metrics.inset + divider + tabs.iter().map(width).sum::<f32>() + metrics.gap * tabs.len().saturating_sub(1) as f32;
    used <= room - MORE_W + 0.5
}

/// The tabs' room, measured as the row paints. What stands beside it (the
/// team filter) comes and goes with the tab, so [`Self::steady`] is the
/// smallest room at the row's present width: a switch never regroups it.
#[derive(Default)]
pub(crate) struct RowRoom {
    outer: std::cell::Cell<f32>,
    track: std::cell::Cell<f32>,
    held: std::cell::Cell<Option<(f32, f32)>>,
}

impl RowRoom {
    /// The room as last painted, 0 before the first paint.
    pub(crate) fn steady(&self) -> f32 {
        let next = steady_room(self.held.get(), self.outer.get(), self.track.get());
        self.held.set(Some(next));
        next.1
    }

    fn note(cell: &std::cell::Cell<f32>, width: gpui::Pixels, window: &mut Window) {
        let width = f32::from(width);
        if (cell.get() - width).abs() > 0.5 {
            cell.set(width);
            window.refresh();
        }
    }
}

/// `(outer, room)` for the next fit: the smaller room while the row keeps
/// its width, else the room there is now. Pure.
fn steady_room(before: Option<(f32, f32)>, outer: f32, room: f32) -> (f32, f32) {
    match before {
        Some((width, held)) if (width - outer).abs() < 1. && held > 0. => (outer, held.min(room)),
        _ => (outer, room),
    }
}

/// A place's room around its label: the insets, the glyph and its gap; a
/// picker's chevron and its gap too.
const PLACE_CHROME_W: f32 = 40.;
const PICKER_CHROME_W: f32 = 56.;
/// Between two places.
const PLACE_GAP_W: f32 = 2.;

/// The widths of the pickers in `room`: each its natural width, else an even
/// share, a short one giving its spare room to the others. Pure.
fn share_widths(natural: &[f32], room: f32) -> Vec<f32> {
    let mut order: Vec<usize> = (0..natural.len()).collect();
    order.sort_by(|a, b| natural[*a].total_cmp(&natural[*b]));
    let mut widths = vec![0.; natural.len()];
    let mut left = room.max(0.);
    for (taken, index) in order.into_iter().enumerate() {
        widths[index] = natural[index].min(left / (natural.len() - taken) as f32);
        left -= widths[index];
    }
    widths
}

/// A picker place's Select props: its targets, the tick only on the
/// recipient (an unselected place has none, so its default is a pick like
/// any other row); an empty menu never opens. Pure.
pub(crate) fn place_props(place: &ComposerPlace, tabs: &[ComposerTab], icon: &dyn Fn(&ComposerTab) -> String, color: &dyn Fn(&ComposerTab) -> Option<String>) -> Value {
    let title = place_title(place.kind);
    let options: Vec<Value> = place
        .menu
        .iter()
        .flatten()
        .filter_map(|value| tabs.iter().find(|tab| tab.value == *value))
        .map(|tab| {
            let mut option = json!({"label": tab.label, "value": tab.value, "icon": icon(tab)});
            if let Some(color) = color(tab) {
                option["iconColor"] = json!(color);
            }
            option
        })
        .collect();
    json!({
        "name": place_test_id(place.kind),
        "title": title,
        "align": "start",
        "popupMinWidth": 240,
        "value": place.value.as_deref().filter(|_| place.selected).unwrap_or_default(),
        "disabled": options.is_empty(),
        "options": options,
    })
}

fn place_title(kind: ComposerTabKind) -> &'static str {
    let copy = &NEW_COMPOSER.copy;
    match kind {
        ComposerTabKind::Issue => &copy.issue,
        ComposerTabKind::Agent => &copy.agent,
        ComposerTabKind::Device => &copy.device,
    }
}

fn place_test_id(kind: ComposerTabKind) -> &'static str {
    let ids = &NEW_COMPOSER.test_ids;
    match kind {
        ComposerTabKind::Issue => ISSUE_TAB,
        ComposerTabKind::Agent => &ids.agent_place,
        ComposerTabKind::Device => &ids.device_place,
    }
}

/// #EXP-2974: the GROUPED row: Issue (a press selects it), the agent picker
/// and the device picker (a press only opens the menu, a pick there selects
/// the target). The look is the quiet Tabs' header with a chevron.
#[allow(clippy::too_many_arguments)]
pub(crate) fn places_element(
    key: &str,
    places: &[ComposerPlace],
    tabs: &[ComposerTab],
    icon: &dyn Fn(&ComposerTab) -> String,
    color: &dyn Fn(&ComposerTab) -> Option<String>,
    room: f32,
    dev_open: Option<ComposerTabKind>,
    on_pick: OnNewPick,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let font = gpui::Font { weight: gpui::FontWeight::MEDIUM, ..window.text_style().font() };
    let natural = |place: &ComposerPlace| shaped_width(&place.label, font.clone(), window) + 1. + if place.menu.is_some() { PICKER_CHROME_W } else { PLACE_CHROME_W };
    let pickers: Vec<f32> = places.iter().filter(|place| place.menu.is_some()).map(natural).collect();
    let fixed: f32 = places.iter().filter(|place| place.menu.is_none()).map(natural).sum();
    let free = if room > 0. { room - MORE_W - fixed - PLACE_GAP_W * places.len().saturating_sub(1) as f32 } else { f32::MAX };
    let mut widths = share_widths(&pickers, free).into_iter();
    h_flex()
        .id(SharedString::from(format!("{key}-{}", NEW_COMPOSER.test_ids.tabs)))
        .min_w_0()
        .flex_shrink_0()
        .items_center()
        .gap(px(PLACE_GAP_W))
        .children(places.iter().map(|place| {
            let own = place.value.as_deref().and_then(|value| tabs.iter().find(|tab| tab.value == value));
            let glyph = own.map_or_else(|| "ui-device".to_string(), icon);
            let tint = own.and_then(color).and_then(|color| crate::issue_header::parse_hex_color(&color));
            let ink = if place.selected { cx.theme().foreground } else { cx.theme().muted_foreground };
            let id = SharedString::from(format!("{key}-{}", place_test_id(place.kind)));
            let title = place_title(place.kind);
            let name = if place.label == title { title.to_string() } else { format!("{title}: {}", place.label) };
            let face = div()
                .id(SharedString::from(format!("{id}-button")))
                .role(gpui::Role::Button)
                .aria_label(SharedString::from(name))
                .aria_toggled(if place.selected { gpui::Toggled::True } else { gpui::Toggled::False })
                .tab_index(0)
                .flex()
                .items_center()
                .justify_center()
                .gap_1()
                .h(px(28.))
                .px(px(10.))
                .rounded(px(9.))
                .cursor_pointer()
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(ink)
                .hover(|face| face.text_color(cx.theme().foreground))
                .when(place.selected, |face| face.bg(if theme::is_light() { gpui::black() } else { gpui::white() }.opacity(0.055)))
                .children(crate::exponential_ui_host::icon_path(&glyph).map(|path| Icon::empty().path(path).size(px(16.)).flex_shrink_0().text_color(tint.unwrap_or(ink))))
                .child(div().min_w_0().truncate().child(SharedString::from(place.label.clone())));
            let Some(_) = &place.menu else {
                let (value, on_pick) = (place.value.clone().unwrap_or_default(), on_pick.clone());
                return face.on_click(move |_, window, cx| on_pick(value.clone(), window, cx)).into_any_element();
            };
            let trigger = face
                .w(px(widths.next().unwrap_or_default().floor()))
                .child(Icon::new(crate::icons::registry::UI_CHEVRON_DOWN).size(px(12.)).flex_shrink_0().text_color(ink.opacity(0.8)))
                .into_any_element();
            let on_pick = on_pick.clone();
            let on_change: crate::select_host::OnSelectChange = Rc::new(move |value, window, cx| {
                if !value.is_empty() {
                    on_pick(value, window, cx);
                }
            });
            crate::select_host::SelectHost {
                key: id.clone(),
                element_id: id,
                props: place_props(place, tabs, icon, color),
                mount: Some(crate::select_host::Hosted::Trigger(trigger)),
                style: None,
                open: false,
                open_on_mount: dev_open == Some(place.kind),
                on_change,
            }
            .render()
        }))
        .into_any_element()
}

/// The Tabs' change event name.
const TABS_CHANGE: &str = "new-composer-tab";

/// The tabs' genUI surface, kept across frames.
struct TabsSlot {
    view: gpui::Entity<eui_gpui::view::SurfaceView>,
    on_pick: Rc<RefCell<Option<(OnNewPick, gpui::AnyWindowHandle)>>>,
    shown: Value,
    selected: String,
}

struct TabsPlugin {
    inner: Rc<dyn eui_gpui::host::HostPlugin>,
    on_pick: Rc<RefCell<Option<(OnNewPick, gpui::AnyWindowHandle)>>>,
}

impl eui_gpui::host::HostPlugin for TabsPlugin {
    fn icon(&self, name: &str) -> Option<SharedString> {
        self.inner.icon(name)
    }

    fn on_unknown(&self, node: &eui_core::surface::PlacedNode) {
        self.inner.on_unknown(node)
    }

    fn on_action(&self, event: &eui_gpui::host::ActionEvent, cx: &mut App) {
        if event.name != TABS_CHANGE {
            return;
        }
        let Some(value) = event.payload.as_ref().and_then(|p| p["value"].as_str()).map(str::to_string) else { return };
        let Some((on_pick, window)) = self.on_pick.borrow().clone() else { return };
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| on_pick(value, window, cx));
        });
    }
}

/// THE genUI Tabs of the top row, in their own surface (`key` namespaces
/// the kept state), `selected` written to `/tab`.
/// The painted row, measured ([`tabs_fit`] reads it): each header's width
/// by label, and the row's gaps, divider and insets.
#[derive(Default)]
pub(crate) struct TabMeasure {
    pub headers: std::collections::HashMap<String, f32>,
    pub metrics: Option<FitMetrics>,
}

pub(crate) type TabWidths = Rc<RefCell<TabMeasure>>;

impl TabMeasure {
    /// The fit's metrics: as painted, else the defaults.
    pub(crate) fn fit_metrics(&self) -> FitMetrics {
        self.metrics.unwrap_or_default()
    }
}

/// A header's width: as painted, else its label's shaped width plus the
/// chrome the painted headers showed (their width less their label's), a
/// hair under so an unpainted tab gets painted (then measured, then the
/// row re-fits on the real width) rather than left out on a guess. Before
/// anything painted: the label plus [`TAB_CHROME_W`].
pub(crate) fn header_width(label: &str, widths: &TabWidths, window: &Window) -> f32 {
    let measure = widths.borrow();
    if let Some(width) = measure.headers.get(label) {
        return *width;
    }
    estimate_width(label_width(label, window), measure.headers.iter().map(|(label, width)| (label_width(label, window), *width)))
}

/// An unpainted header's estimate from its label's width and the painted
/// headers' (label width, header width) pairs. Pure.
pub(crate) fn estimate_width(label: f32, painted: impl Iterator<Item = (f32, f32)>) -> f32 {
    let (count, chrome) = painted.fold((0usize, 0f32), |(count, chrome), (label, width)| (count + 1, chrome + (width - label)));
    match count {
        0 => label + TAB_CHROME_W,
        count => (label + chrome / count as f32) * 0.95,
    }
}

/// The row's metrics from its painted headers (`(x, w)` per header, which
/// have a divider before them) and its hug width: the gap = the room
/// between two headers without a divider, the divider = the extra room
/// before the one with it, the inset = what the row holds beyond its
/// headers and those. None until every header painted. Pure.
pub(crate) fn measured_metrics(frames: &[Option<(f32, f32)>], separated: &[bool], hug: f32) -> Option<FitMetrics> {
    let frames: Vec<(f32, f32)> = frames.iter().copied().collect::<Option<_>>()?;
    if frames.is_empty() || hug <= 0. {
        return None;
    }
    let spaces: Vec<(f32, bool)> = frames.windows(2).enumerate().map(|(i, pair)| (pair[1].0 - (pair[0].0 + pair[0].1), separated.get(i + 1).copied().unwrap_or(false))).collect();
    let plain: Vec<f32> = spaces.iter().filter(|(_, sep)| !sep).map(|(space, _)| *space).collect();
    let gap = if plain.is_empty() { TAB_GAP_W } else { plain.iter().sum::<f32>() / plain.len() as f32 }.max(0.);
    // A divider before the first header sits in its x.
    let separator = if separated.first() == Some(&true) {
        frames[0].0
    } else {
        spaces.iter().find(|(_, sep)| *sep).map_or(0., |(space, _)| space - gap)
    }
    .max(0.);
    let headers: f32 = frames.iter().map(|(_, w)| w).sum();
    let divider = if separated.iter().any(|sep| *sep) { separator } else { 0. };
    let inset = (hug - headers - gap * (frames.len() - 1) as f32 - divider).max(0.);
    Some(FitMetrics { gap, separator, inset })
}

pub(crate) fn tabs_element(key: &str, tree: Value, selected: String, on_pick: OnNewPick, widths: TabWidths) -> AnyElement {
    let key = SharedString::from(format!("{key}-new-composer-tabs"));
    let labels: Vec<String> = tree["props"]["tabs"].as_array().map(|tabs| tabs.iter().map(|tab| tab["label"].as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default();
    let separated: Vec<bool> = tree["props"]["tabs"].as_array().map(|tabs| tabs.iter().map(|tab| tab["separatorBefore"].as_bool() == Some(true)).collect()).unwrap_or_default();
    crate::picker::deferred(move |window, cx| {
        let slot = window.use_keyed_state(key.clone(), cx, |window, cx| {
            let on_pick = Rc::new(RefCell::new(None));
            let plugin = Rc::new(TabsPlugin { inner: Rc::new(crate::exponential_ui_host::IdePlugin { media_origin: String::new(), uploads: None }), on_pick: on_pick.clone() });
            let view = cx.new(|cx| {
                let options = eui_gpui::view::SurfaceViewOptions {
                    surface_id: "new-composer-tabs".into(),
                    theme: eui_core::themes::builtin_theme(crate::exponential_ui_host::THEME_ID),
                    mode: theme::mode(),
                    host: plugin,
                    // #EXP-2696: laid out wide, the host's box hugs the tabs.
                    width: Some(crate::select_host::HUG_LAYOUT_WIDTH),
                    ..Default::default()
                };
                eui_gpui::view::SurfaceView::new(options, window, cx)
            });
            TabsSlot { view, on_pick, shown: Value::Null, selected: String::new() }
        });
        let handle = window.window_handle();
        let view = slot.update(cx, |slot, cx| {
            *slot.on_pick.borrow_mut() = Some((on_pick.clone(), handle));
            if slot.shown != tree {
                slot.shown = tree.clone();
                // A row around the Tabs so they hug their headers (a root
                // node fills the surface's width).
                let row = json!({"id": "new-composer-tabs-row", "component": "Box", "style": {"display": "flex", "flexDirection": "row"}, "children": [tree.clone()]});
                if let Ok(nested) = serde_json::from_value::<eui_core::types::NestedNode>(row) {
                    slot.view.update(cx, |view, cx| view.set_nested(nested, cx));
                }
                slot.selected.clear();
            }
            if slot.selected != selected {
                slot.selected = selected.clone();
                slot.view.update(cx, |view, cx| {
                    let _ = view.set_data("/tab", Some(json!(selected)), cx);
                });
            }
            slot.view.clone()
        });
        let width = crate::select_host::hug_width(&view, &NEW_COMPOSER.test_ids.tabs, &key, window, cx);
        // Each header as painted (`<tabs>.tab.<i>`), and the row's gaps,
        // divider and insets, for the next fit (a change re-fits).
        let mut changed = false;
        {
            let surface = view.read(cx);
            let frames: Vec<Option<(f32, f32)>> = (0..labels.len())
                .map(|index| surface.index_of(&format!("{}.tab.{index}", NEW_COMPOSER.test_ids.tabs)).and_then(|node| surface.frame(node)).map(|frame| (frame.x, frame.w)).filter(|(_, w)| *w > 0.))
                .collect();
            let mut measure = widths.borrow_mut();
            for (label, frame) in labels.iter().zip(&frames) {
                let Some((_, w)) = frame else { continue };
                if measure.headers.get(label).is_none_or(|width| (width - w).abs() > 0.5) {
                    measure.headers.insert(label.clone(), *w);
                    changed = true;
                }
            }
            if let Some(metrics) = measured_metrics(&frames, &separated, width) {
                if measure.metrics.is_none_or(|old| (old.gap - metrics.gap).abs() > 0.5 || (old.separator - metrics.separator).abs() > 0.5 || (old.inset - metrics.inset).abs() > 0.5) {
                    measure.metrics = Some(metrics);
                    changed = true;
                }
            }
        }
        if changed {
            window.refresh();
        }
        // Its headers' width; it gives way before `···` if the fit was off.
        div().id(key.clone()).flex_shrink(1.).min_w_0().w(px(width)).overflow_hidden().child(view).into_any_element()
    })
    .into_any_element()
}

/// One team of the filter: id, name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FilterTeam {
    pub id: String,
    pub name: String,
}

/// THE team filter's Select props: multiple, subtle; the All teams row
/// first (the default, the only checked row), then the teams under their
/// header, unchecked until picked; every row alike (a label, no icon or
/// avatar: All teams looks like the team rows, web parity). Pure.
pub(crate) fn team_filter_props(filter: &TeamFilter, teams: &[FilterTeam]) -> Value {
    let copy = &NEW_COMPOSER.copy;
    let all = &NEW_COMPOSER.team_filter.all_value;
    let mut options = vec![json!({"label": copy.all_teams, "value": all})];
    options.extend(teams.iter().map(|team| json!({"label": team.name, "value": team.id, "section": copy.teams})));
    let value = match filter {
        TeamFilter::All => all.clone(),
        TeamFilter::Teams(ids) => ids.join(","),
    };
    let named: Vec<(String, String)> = teams.iter().map(|team| (team.id.clone(), team.name.clone())).collect();
    json!({
        "name": NEW_COMPOSER.test_ids.team_filter,
        "title": copy.teams,
        "multiple": true,
        "triggerVariant": "subtle",
        "align": "end",
        "placeholder": domain::new_composer::team_filter_label(filter, &named),
        "countLabel": copy.teams_count,
        "value": value,
        "options": options,
    })
}

/// The filter after the Select reported its checked set `raw` (comma-joined):
/// the one row the press toggled, through `teamFilterPick`. Pure.
pub(crate) fn team_filter_change(current: &TeamFilter, raw: &str, team_ids: &[String]) -> TeamFilter {
    let all = NEW_COMPOSER.team_filter.all_value.as_str();
    let before: Vec<&str> = match current {
        TeamFilter::All => vec![all],
        TeamFilter::Teams(ids) => ids.iter().map(String::as_str).collect(),
    };
    let after: Vec<&str> = raw.split(',').filter(|value| !value.is_empty()).collect();
    let toggled = after.iter().find(|value| !before.contains(value)).or_else(|| before.iter().find(|value| !after.contains(value)));
    match toggled {
        Some(&pick) => team_filter_pick(current, pick, team_ids),
        None => current.clone(),
    }
}

/// THE team filter (`new-composer-teams`).
pub(crate) fn team_filter_select(key: &str, filter: &TeamFilter, teams: &[FilterTeam], disabled: bool, dev_open: bool, on_set: Rc<dyn Fn(TeamFilter, &mut Window, &mut App)>) -> AnyElement {
    let mut props = team_filter_props(filter, teams);
    if disabled {
        props["disabled"] = json!(true);
    }
    let current = filter.clone();
    let ids: Vec<String> = teams.iter().map(|team| team.id.clone()).collect();
    let on_change: crate::select_host::OnSelectChange = Rc::new(move |raw, window, cx| {
        let next = team_filter_change(&current, &raw, &ids);
        if next != current {
            on_set(next, window, cx);
        }
    });
    let id = SharedString::from(format!("{key}-{}", NEW_COMPOSER.test_ids.team_filter));
    crate::select_host::SelectHost { key: id.clone(), element_id: id, props, mount: None, style: None, open: false, open_on_mount: dev_open, on_change }.render()
}

/// The `···` menu's Select props: Discard draft while there is one (#EXP-2974:
/// a target never hides in it). Pure.
pub(crate) fn more_props(can_discard: bool) -> Value {
    let copy = &NEW_COMPOSER.copy;
    let options: Vec<Value> = can_discard.then(|| json!({"label": copy.discard, "value": DISCARD, "icon": "ui-close"})).into_iter().collect();
    json!({"name": NEW_COMPOSER.test_ids.more, "title": copy.more, "value": "", "options": options, "popupMinWidth": 200})
}

/// The `···` button with its menu (THE Select under the host's trigger);
/// None = nothing to list.
pub(crate) fn more_menu(key: &str, props: Value, on_pick: OnNewPick, cx: &App) -> Option<AnyElement> {
    if props["options"].as_array().is_none_or(Vec::is_empty) {
        return None;
    }
    let trigger = Button::new(SharedString::from(format!("{key}-{}-button", NEW_COMPOSER.test_ids.more)))
        .ghost()
        .web_icon_xs()
        .icon(Icon::new(crate::icons::registry::UI_MORE).text_color(cx.theme().muted_foreground))
        .tooltip(SharedString::from(NEW_COMPOSER.copy.more.clone()))
        .into_any_element();
    let on_change: crate::select_host::OnSelectChange = Rc::new(move |value, window, cx| {
        if !value.is_empty() {
            on_pick(value, window, cx);
        }
    });
    let id = SharedString::from(format!("{key}-{}", NEW_COMPOSER.test_ids.more));
    Some(
        crate::select_host::SelectHost {
            key: id.clone(),
            element_id: id,
            props,
            mount: Some(crate::select_host::Hosted::Trigger(trigger)),
            style: None,
            open: false,
            open_on_mount: false,
            on_change,
        }
        .render(),
    )
}

/// A ghost icon button of the top row's right end (expand, close).
fn header_button(id: &str, icon: crate::icons::ExpIcon, tooltip: &str, on_press: OnNewPress, cx: &App) -> AnyElement {
    Button::new(SharedString::from(id.to_string()))
        .ghost()
        .web_icon_xs()
        .icon(Icon::new(icon).text_color(cx.theme().muted_foreground))
        .tooltip(SharedString::from(tooltip.to_string()))
        .on_click(move |_, window, cx| on_press(window, cx))
        .into_any_element()
}

/// The top row's right end on a floating composer: expand / collapse, close.
pub(crate) fn window_buttons(key: &str, expanded: bool, on_expand: OnNewPress, on_close: OnNewPress, cx: &App) -> Vec<AnyElement> {
    let copy = &NEW_COMPOSER.copy;
    let ids = &NEW_COMPOSER.test_ids;
    let (icon, label) = if expanded { (crate::icons::registry::UI_MINIMIZE, &copy.collapse) } else { (crate::icons::registry::UI_MAXIMIZE, &copy.expand) };
    vec![
        header_button(&format!("{key}-{}", ids.expand), icon, label, on_expand, cx),
        header_button(&format!("{key}-{}", ids.close), crate::icons::registry::UI_CLOSE, &copy.close, on_close, cx),
    ]
}

/// THE TOP ROW: the tabs and `···` on the left (they give way first), the
/// team filter and the window buttons pinned right.
pub(crate) fn top_row(key: &str, tabs: AnyElement, more: Option<AnyElement>, filter: Option<AnyElement>, end: Vec<AnyElement>, room: Rc<RowRoom>) -> AnyElement {
    let outer = room.clone();
    h_flex()
        .id(SharedString::from(format!("{key}-{}-top", NEW_COMPOSER.test_ids.root)))
        .relative()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_1()
        .child(
            h_flex()
                .relative()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_1()
                .overflow_hidden()
                .child(tabs)
                .children(more)
                // The tabs' room ([`RowRoom`]): a change redraws once.
                .on_prepaint(move |bounds, window, _| RowRoom::note(&room.track, bounds.size.width, window)),
        )
        .child(h_flex().flex_shrink_0().items_center().gap_0p5().children(filter).children(end))
        .on_prepaint(move |bounds, window, _| RowRoom::note(&outer.outer, bounds.size.width, window))
        .into_any_element()
}

/// The values row's widest Select: a longer value ellipsizes (clips) here.
pub(crate) const BOTTOM_VALUE_MAX_W: f32 = 240.;
/// The fade over the row's clipped end.
const BOTTOM_FADE_W: f32 = 32.;

/// The fade over the row's end shows while values sit past it: the row
/// overflows (`max` > 0) and is not scrolled to its end (`offset` is the
/// scroll's negative x). Pure.
pub(crate) fn bottom_fade_shows(offset: f32, max: f32) -> bool {
    max > 0.5 && -offset < max - 0.5
}

/// The row's cross-fade on a tab switch (`motion.switchMs`; reduced motion
/// = none). Pure.
pub(crate) fn bottom_row_switch_ms(reduced: bool) -> Option<u64> {
    (!reduced).then_some(NEW_COMPOSER.motion.switch_ms).filter(|ms| *ms > 0)
}

/// THE BOTTOM ROW (new-composer.json plan v4): the selected tab's Selects in
/// a quiet row UNDER the box (outside its border), left-aligned, each
/// ellipsizing at [`BOTTOM_VALUE_MAX_W`], the row scrolling behind a fade
/// at its end when too long; `tab` keys the cross-fade a switch plays.
/// `+` and send / Create stay in the box ([`crate::composer::GlassComposer::cluster_end`]).
pub(crate) fn bottom_row(key: &str, tab: &str, values: Vec<AnyElement>) -> AnyElement {
    let id = SharedString::from(format!("{key}-{}", NEW_COMPOSER.test_ids.bottom_row));
    let fade_id = SharedString::from(format!("{id}-{tab}"));
    let empty = values.is_empty();
    crate::picker::deferred(move |window, cx| {
        let scroll = window.use_keyed_state(SharedString::from(format!("{id}-scroll")), cx, |_, _| gpui::ScrollHandle::new()).read(cx).clone();
        let fade = bottom_fade_shows(f32::from(scroll.offset().x), f32::from(scroll.max_offset().x));
        let ground = crate::surface::page_ground();
        let row = h_flex()
            .id(id.clone())
            .w_full()
            .min_w_0()
            .items_center()
            .gap_1()
            // A target that is not ready has no values; the row keeps its place.
            .when(empty, |row| row.h(px(28.)))
            .overflow_x_scroll()
            .track_scroll(&scroll)
            .children(values.into_iter().map(|value| div().flex_shrink_0().min_w_0().max_w(px(BOTTOM_VALUE_MAX_W)).overflow_hidden().child(value)));
        let framed = div()
            .relative()
            .w_full()
            .min_w_0()
            .px_1()
            .child(row)
            .when(fade, |framed| {
                framed.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(px(BOTTOM_FADE_W))
                        .bg(gpui::linear_gradient(90., gpui::linear_color_stop(ground.opacity(0.), 0.), gpui::linear_color_stop(ground, 1.))),
                )
            });
        match bottom_row_switch_ms(theme::motion::reduce_motion()) {
            Some(ms) => framed
                .with_animation(
                    fade_id.clone(),
                    gpui::Animation::new(std::time::Duration::from_millis(ms)).with_easing(theme::motion::standard()),
                    |framed, delta| framed.opacity(delta),
                )
                .into_any_element(),
            None => framed.into_any_element(),
        }
    })
    .into_any_element()
}

/// The primary action's label (`send` is the round arrow, `create` the
/// Create issue button).
pub(crate) fn create_label() -> SharedString {
    SharedString::from(NEW_COMPOSER.copy.create_issue.clone())
}

/// The New composer's draft target.
pub(crate) fn draft_target(cx: &App) -> Option<domain::composer_draft::Target> {
    let me = crate::queries::active_account(cx)?.user_id;
    Some(domain::composer_draft::Target::new(domain::composer_draft::Kind::New, me))
}

/// "Draft saved · Reopen": a closing composer kept its draft; Reopen opens
/// it again, floating, restored.
pub(crate) fn draft_saved_toast(cx: &mut App) {
    let copy = &NEW_COMPOSER.copy;
    let toast = crate::toast::Toast::info(copy.draft_saved.clone()).action(copy.reopen.clone(), |window, cx| {
        crate::composer_dialog::open_new(window, cx, crate::navigation::ChatSeed::default());
    });
    crate::toast::show_in_active_window(toast, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::new_composer::{composer_row, composer_tabs, ComposerFormFactor, ComposerTabsDevice, ComposerTabsInput};

    fn agent(id: &str, name: &str, role: &str, sort: f64) -> domain::rows::AgentDefRow {
        serde_json::from_value(json!({"id": id, "name": name, "role": role, "owner_id": "u1", "sort_order": sort})).unwrap()
    }

    fn sample() -> ComposerTabs {
        let agents = vec![agent("a0", "Assistant", "assistant", 0.), agent("a1", "Builder", "agent", 1.)];
        let devices = vec![ComposerTabsDevice { id: "d1".into(), name: "mint".into(), online: true, coding: true }];
        tabs_of(&agents, &devices, None)
    }

    fn tabs_of(agents: &[domain::rows::AgentDefRow], devices: &[ComposerTabsDevice], picked: Option<&str>) -> ComposerTabs {
        composer_tabs(agents, ComposerTabsInput { me: Some("u1"), devices, picked, picked_name: None, agents_loaded: true, devices_loaded: true })
    }

    /// The tabs: ONE quiet Tabs bound to `/tab`, the divider before the
    /// first device, agents tinted, Issue and the Assistant not.
    #[test]
    fn the_tabs_are_one_quiet_row() {
        let tree = tabs_tree(&sample().tabs, &|tab| tab.value.clone(), &|tab| (tab.value == "agent:a1").then(|| "#ff0000".to_string()));
        assert_eq!(tree["component"], "Tabs");
        assert_eq!(tree["props"]["variant"], "quiet");
        assert_eq!(tree["props"]["value"], json!({"@path": "/tab"}));
        let tabs = tree["props"]["tabs"].as_array().unwrap();
        let labels: Vec<&str> = tabs.iter().map(|t| t["label"].as_str().unwrap()).collect();
        assert_eq!(labels, ["Issue", "Assistant", "Builder", "mint"]);
        assert_eq!(tabs[2]["iconColor"], "#ff0000");
        assert!(tabs[1].get("iconColor").is_none());
        assert_eq!(tabs[3]["separatorBefore"], true);
        assert!(tabs[0].get("separatorBefore").is_none());
    }

    /// All teams is the default and the only checked row; the teams sit
    /// under their header.
    #[test]
    fn the_team_filter_checks_all_alone() {
        let teams = vec![
            FilterTeam { id: "t1".into(), name: "Erechnung".into() },
            FilterTeam { id: "t2".into(), name: "Exponential".into() },
            FilterTeam { id: "t3".into(), name: "Nova".into() },
        ];
        let props = team_filter_props(&TeamFilter::All, &teams);
        assert_eq!(props["value"], "all");
        assert_eq!(props["multiple"], true);
        assert_eq!(props["triggerVariant"], "subtle");
        assert_eq!(props["placeholder"], "All teams");
        assert_eq!(props["options"][0]["label"], "All teams");
        assert_eq!(props["options"][1]["section"], "Teams");
        let ids: Vec<String> = teams.iter().map(|t| t.id.clone()).collect();
        // From All, a team checks just it (the Select reports `all,t2`).
        let next = team_filter_change(&TeamFilter::All, "all,t2", &ids);
        assert_eq!(next, TeamFilter::Teams(vec!["t2".into()]));
        // A second one adds it; unchecking the last returns to All.
        let next = team_filter_change(&next, "t2,t1", &ids);
        assert_eq!(next, TeamFilter::Teams(vec!["t1".into(), "t2".into()]));
        assert_eq!(team_filter_change(&TeamFilter::Teams(vec!["t2".into()]), "", &ids), TeamFilter::All);
        // Pressing All resets.
        assert_eq!(team_filter_change(&TeamFilter::Teams(vec!["t2".into()]), "t2,all", &ids), TeamFilter::All);
        assert_eq!(team_filter_props(&TeamFilter::Teams(vec!["t1".into(), "t3".into()]), &teams)["placeholder"], "2 teams");
    }

    /// Uniformity: All teams and the team rows look alike (a label, no
    /// icon, no avatar).
    #[test]
    fn every_team_filter_row_is_a_plain_label() {
        let teams = vec![FilterTeam { id: "t1".into(), name: "Erechnung".into() }];
        let props = team_filter_props(&TeamFilter::All, &teams);
        for option in props["options"].as_array().unwrap() {
            assert!(option.get("icon").is_none() && option.get("image").is_none(), "{option}");
        }
    }

    /// The row under the box: the fade shows only while values sit past
    /// its end; a switch cross-fades over `motion.switchMs` unless motion
    /// is reduced.
    #[test]
    fn the_row_under_the_box_fades_and_cross_fades() {
        assert!(!bottom_fade_shows(0., 0.), "no overflow, no fade");
        assert!(bottom_fade_shows(0., 120.), "overflowing at its start");
        assert!(bottom_fade_shows(-60., 120.), "scrolled midway");
        assert!(!bottom_fade_shows(-120., 120.), "scrolled to its end");
        assert_eq!(bottom_row_switch_ms(false), Some(NEW_COMPOSER.motion.switch_ms));
        assert_eq!(bottom_row_switch_ms(true), None);
    }

    /// Every tab at its natural width beside `···`, or the row groups.
    #[test]
    fn a_narrow_row_does_not_fit_its_tabs() {
        let tabs = sample().tabs;
        assert_eq!(tabs.len(), 4);
        let exact = 4. * 100. + 3. * TAB_GAP_W + MORE_W;
        assert!(tabs_fit(&tabs, exact, &|_| 100., FitMetrics::default()));
        assert!(!tabs_fit(&tabs, exact - 1., &|_| 100., FitMetrics::default()));
        assert!(tabs_fit(&tabs, 0., &|_| 100., FitMetrics::default()), "unmeasured");
        // The measured divider and insets count.
        let metrics = FitMetrics { gap: 2., separator: 9., inset: 6. };
        let exact = 6. + 9. + 4. * 100. + 3. * 2. + MORE_W;
        assert!(tabs_fit(&tabs, exact, &|_| 100., metrics));
        assert!(!tabs_fit(&tabs, exact - 1., &|_| 100., metrics));
    }

    /// The team filter coming and going never flips the row back and forth;
    /// a resize measures anew.
    #[test]
    fn the_room_holds_still_across_a_tab_switch() {
        let held = steady_room(None, 800., 780.);
        assert_eq!(held, (800., 780.));
        let held = steady_room(Some(held), 800., 660.);
        assert_eq!(held, (800., 660.));
        assert_eq!(steady_room(Some(held), 800., 780.), (800., 660.));
        assert_eq!(steady_room(Some(held), 900., 880.), (900., 880.));
        assert_eq!(steady_room(Some((0., 0.)), 0., 500.), (0., 500.), "nothing painted yet");
    }

    #[test]
    fn the_pickers_share_their_room() {
        assert_eq!(share_widths(&[100., 120.], 300.), [100., 120.]);
        assert_eq!(share_widths(&[300., 300.], 200.), [100., 100.]);
        assert_eq!(share_widths(&[60., 300.], 200.), [60., 140.]);
        assert_eq!(share_widths(&[300., 60.], 200.), [140., 60.]);
        assert_eq!(share_widths(&[300.], 200.), [200.]);
        assert_eq!(share_widths(&[300., 60.], -5.), [0., 0.]);
        assert_eq!(share_widths(&[300., 60.], f32::MAX), [300., 60.]);
    }

    /// The grouped row: the agent picker ticks the recipient, the device
    /// picker, not picked, ticks nothing.
    #[test]
    fn the_pickers_list_their_targets() {
        let tabs = sample();
        let row = composer_row(&tabs, ComposerFormFactor::Wide, false);
        assert!(row.grouped);
        let color = |tab: &ComposerTab| (tab.value == "agent:a1").then(|| "#ff0000".to_string());
        let agent = place_props(&row.places[1], &tabs.tabs, &|tab| tab.value.clone(), &color);
        assert_eq!(agent["value"], "agent:a0");
        assert_eq!(agent["options"][1], json!({"label": "Builder", "value": "agent:a1", "icon": "agent:a1", "iconColor": "#ff0000"}));
        assert_eq!(agent["disabled"], false);
        let device = place_props(&row.places[2], &tabs.tabs, &|tab| tab.value.clone(), &color);
        assert_eq!((device["value"].as_str(), device["title"].as_str()), (Some(""), Some("Device")));
        let empty = ComposerPlace { menu: Some(Vec::new()), ..row.places[2].clone() };
        assert_eq!(place_props(&empty, &tabs.tabs, &|_| String::new(), &color)["disabled"], true);
    }

    /// The painted row's gaps, divider and insets; an unpainted header's
    /// estimate rides on the painted headers' chrome, a hair under.
    #[test]
    fn the_row_measures_itself() {
        // Headers at 4, 4+80+6, … the third behind a 10 px divider; 4 px
        // after the last.
        let frames = [Some((4., 80.)), Some((90., 60.)), Some((166., 70.))];
        let metrics = measured_metrics(&frames, &[false, false, true], 240.).unwrap();
        assert_eq!(metrics.gap, 6.);
        assert_eq!(metrics.separator, 10.);
        assert_eq!(metrics.inset, 240. - 210. - 12. - 10.);
        assert!(measured_metrics(&[Some((0., 80.)), None], &[false, false], 100.).is_none());
        assert_eq!(estimate_width(40., std::iter::empty()), 40. + TAB_CHROME_W);
        let estimate = estimate_width(40., [(50., 80.), (30., 60.)].into_iter());
        assert!(estimate < 70. && estimate > 65.);
    }

    /// #EXP-2974: `···` holds Discard draft alone, never a target.
    #[test]
    fn the_more_menu_only_discards() {
        let props = more_props(true);
        assert_eq!(props["options"].as_array().unwrap().len(), 1);
        assert_eq!(props["options"][0]["value"], DISCARD);
        assert_eq!(props["options"][0]["label"], "Discard draft");
        assert!(more_props(false)["options"].as_array().unwrap().is_empty());
    }
}
