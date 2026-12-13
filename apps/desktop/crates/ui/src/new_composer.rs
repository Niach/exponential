//! #EXP-2696 (`new-composer.json`, `domain::new_composer`): THE New
//! composer's desktop pieces, one for issues and chats behind the one New
//! button. The composer itself is [`crate::chat_screen::ChatScreenView`]
//! (Home hosts it INLINE, every other opener FLOATS it in
//! [`crate::composer_dialog`]); this module draws what the fixture adds:
//!
//! - the TOP ROW: THE genUI Tabs (Issue · agents · a divider · the online
//!   coding devices) and the `···` menu, then the team filter, expand and
//!   close on the right ([`top_row`]);
//! - the TEAM FILTER: THE genUI Select, multiple, subtle; All teams the
//!   default and the only checked row ([`team_filter_select`]);
//! - the BOTTOM ROW: the Selects in a quiet row UNDER the box, ellipsizing
//!   then scrolling behind a fade, cross-fading on a tab switch; `+` and
//!   send / Create stay in the box and never shrink ([`bottom_row`]);
//! - the DRAFT: the one `new:<userId>` row, its dot on the New button and
//!   the "Draft saved · Reopen" toast ([`draft_key`], [`has_draft`],
//!   [`draft_saved_toast`]).

use std::cell::RefCell;
use std::rc::Rc;

use domain::new_composer::{
    team_filter_pick, ComposerTab, ComposerTabKind, ComposerTabs, TeamFilter, NEW_COMPOSER,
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
pub(crate) fn tabs_tree(tabs: &ComposerTabs, icon: &dyn Fn(&ComposerTab) -> String, color: &dyn Fn(&ComposerTab) -> Option<String>) -> Value {
    let headers: Vec<Value> = tabs
        .visible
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
    let font = window.text_style().font();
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

/// The row as wide as `room` lets it be: the fixture's `maxVisible` is the
/// most, and a narrower card moves the last tabs into `···` too, the
/// SELECTED one never (it keeps the last visible place), the divider
/// before the first device still shown. `···` takes its room only when
/// it shows (`more`: it lists something besides the tabs, Discard draft;
/// else only once a tab goes into it). Pure.
pub(crate) fn fit_tabs(mut tabs: ComposerTabs, room: f32, width: &dyn Fn(&ComposerTab) -> f32, metrics: FitMetrics, more: bool) -> ComposerTabs {
    let total = |visible: &[ComposerTab]| {
        let divider = if visible.iter().any(|tab| tab.kind == ComposerTabKind::Device) { metrics.separator } else { 0. };
        metrics.inset + divider + visible.iter().map(width).sum::<f32>() + metrics.gap * visible.len().saturating_sub(1) as f32
    };
    if more || !tabs.overflow.is_empty() || total(&tabs.visible) > room {
        let room = room - MORE_W;
        while tabs.visible.len() > 1 && total(&tabs.visible) > room {
            let Some(drop) = tabs.visible.iter().rposition(|tab| tab.value != tabs.selected) else { break };
            let tab = tabs.visible.remove(drop);
            tabs.overflow.insert(0, ComposerTab { separator_before: false, ..tab });
        }
    }
    let mut seen_device = false;
    for tab in &mut tabs.visible {
        let is_device = tab.kind == ComposerTabKind::Device;
        tab.separator_before = is_device && !seen_device;
        seen_device |= is_device;
    }
    tabs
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
/// The painted row, measured ([`fit_tabs`] reads it): each header's width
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
                    mode: eui_core::theme::Mode::Dark,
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
    crate::select_host::SelectHost { key: id.clone(), element_id: id, props, mount: Some(crate::select_host::Hosted::Hug), style: None, open: false, open_on_mount: dev_open, on_change }.render()
}

/// The `···` menu's Select props: the tabs that did not fit, then Discard
/// draft while there is one. Pure.
pub(crate) fn more_props(overflow: &[ComposerTab], icon: &dyn Fn(&ComposerTab) -> String, can_discard: bool) -> Value {
    let copy = &NEW_COMPOSER.copy;
    let mut options: Vec<Value> = overflow.iter().map(|tab| json!({"label": tab.label, "value": tab.value, "icon": icon(tab)})).collect();
    if can_discard {
        options.push(json!({"label": copy.discard, "value": DISCARD, "icon": "ui-close"}));
    }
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
pub(crate) fn top_row(key: &str, tabs: AnyElement, more: Option<AnyElement>, filter: Option<AnyElement>, end: Vec<AnyElement>, room: Rc<std::cell::Cell<f32>>) -> AnyElement {
    h_flex()
        .id(SharedString::from(format!("{key}-{}-top", NEW_COMPOSER.test_ids.root)))
        .w_full()
        .min_w_0()
        .items_center()
        .gap_1()
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_1()
                .overflow_hidden()
                .child(tabs)
                .children(more)
                // The tabs' room ([`fit_tabs`]): a change redraws once.
                .on_prepaint(move |bounds, window, _| {
                    let width = f32::from(bounds.size.width);
                    if (room.get() - width).abs() > 0.5 {
                        room.set(width);
                        window.refresh();
                    }
                }),
        )
        .child(h_flex().flex_shrink_0().items_center().gap_0p5().children(filter).children(end))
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

/// The New composer's draft key: `new:<userId>` (None = signed out).
pub(crate) fn draft_key(cx: &App) -> Option<String> {
    draft_target(cx).map(|target| target.key())
}

/// The New composer's draft target.
pub(crate) fn draft_target(cx: &App) -> Option<domain::composer_draft::Target> {
    let me = crate::queries::active_account(cx)?.user_id;
    Some(domain::composer_draft::Target::new(domain::composer_draft::Kind::New, me))
}

/// The New button's draft DOT shows (a `new:` row, or content this client
/// has not written yet).
pub(crate) fn has_draft(cx: &App) -> bool {
    draft_key(cx).is_some_and(|key| crate::composer_drafts::has_draft(&key, cx))
}

/// The DOT itself (`new-button-draft-dot`): 6 px, the primary colour.
pub(crate) fn draft_dot(cx: &App) -> AnyElement {
    div()
        .id(SharedString::from(NEW_COMPOSER.test_ids.dot.clone()))
        .size(px(6.))
        .rounded_full()
        .bg(cx.theme().primary)
        .into_any_element()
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
    use domain::new_composer::{composer_tabs, ComposerFormFactor, ComposerTabsDevice};

    fn agent(id: &str, name: &str, role: &str, sort: f64) -> domain::rows::AgentDefRow {
        serde_json::from_value(json!({"id": id, "name": name, "role": role, "owner_id": "u1", "sort_order": sort})).unwrap()
    }

    fn sample() -> ComposerTabs {
        let agents = vec![agent("a0", "Assistant", "assistant", 0.), agent("a1", "Builder", "agent", 1.)];
        let devices = vec![ComposerTabsDevice { id: "d1".into(), name: "mint".into(), online: true, coding: true }];
        composer_tabs(&agents, Some("u1"), &devices, None, ComposerFormFactor::Wide)
    }

    /// The tabs: ONE quiet Tabs bound to `/tab`, the divider before the
    /// first device, agents tinted, Issue and the Assistant not.
    #[test]
    fn the_tabs_are_one_quiet_row() {
        let tree = tabs_tree(&sample(), &|tab| tab.value.clone(), &|tab| (tab.value == "agent:a1").then(|| "#ff0000".to_string()));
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

    /// A narrow row moves the last tabs into `···`, never the selected
    /// one, and keeps the divider before the device it shows.
    #[test]
    fn a_narrow_row_fits_its_tabs() {
        let agents = vec![agent("a0", "Assistant", "assistant", 0.), agent("a1", "Builder", "agent", 1.), agent("a2", "Release", "agent", 2.)];
        let devices = vec![ComposerTabsDevice { id: "d1".into(), name: "mint".into(), online: true, coding: true }];
        let tabs = composer_tabs(&agents, Some("u1"), &devices, Some("device:d1"), ComposerFormFactor::Wide);
        assert_eq!(tabs.visible.len(), 5);
        let fitted = fit_tabs(tabs.clone(), 3. * 100. + 2. * TAB_GAP_W + MORE_W, &|_| 100., FitMetrics::default(), false);
        let shown: Vec<&str> = fitted.visible.iter().map(|tab| tab.value.as_str()).collect();
        assert_eq!(shown, ["issue", "agent:a0", "device:d1"]);
        assert!(fitted.visible[2].separator_before);
        let hidden: Vec<&str> = fitted.overflow.iter().map(|tab| tab.value.as_str()).collect();
        assert_eq!(hidden, ["agent:a1", "agent:a2"]);
        // Room enough: nothing moves.
        assert_eq!(fit_tabs(tabs.clone(), 10_000., &|_| 100., FitMetrics::default(), false), tabs);
        // Everything fits without `···`: its room is not held back.
        let exact = 5. * 100. + 4. * TAB_GAP_W;
        assert_eq!(fit_tabs(tabs.clone(), exact, &|_| 100., FitMetrics::default(), false).visible.len(), 5);
        assert_eq!(fit_tabs(tabs.clone(), exact - 1., &|_| 100., FitMetrics::default(), false).visible.len(), 4);
        // A shown `···` (Discard draft) holds its room back.
        assert_eq!(fit_tabs(tabs.clone(), exact, &|_| 100., FitMetrics::default(), true).visible.len(), 4);
        // The measured divider and insets count.
        let metrics = FitMetrics { gap: 2., separator: 9., inset: 6. };
        assert_eq!(fit_tabs(tabs.clone(), 6. + 9. + 5. * 100. + 4. * 2., &|_| 100., metrics, false).visible.len(), 5);
        assert_eq!(fit_tabs(tabs.clone(), 6. + 9. + 5. * 100. + 4. * 2. - 1., &|_| 100., metrics, false).visible.len(), 4);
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

    #[test]
    fn the_more_menu_lists_the_overflow_then_discard() {
        let tab = ComposerTab { value: "agent:a9".into(), kind: ComposerTabKind::Agent, label: "Release".into(), separator_before: false };
        let props = more_props(&[tab], &|_| "x".into(), true);
        assert_eq!(props["options"][0]["value"], "agent:a9");
        assert_eq!(props["options"][1]["value"], DISCARD);
        assert_eq!(props["options"][1]["label"], "Discard draft");
        assert!(more_props(&[], &|_| "x".into(), false)["options"].as_array().unwrap().is_empty());
    }
}
