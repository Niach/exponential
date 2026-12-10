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
//! - the BOTTOM ROW's frame: the values shrink, `+` and send / Create never
//!   do ([`bottom_row`]);
//! - the DRAFT: the one `new:<userId>` row, its dot on the New button and
//!   the "Draft saved · Reopen" toast ([`draft_key`], [`has_draft`],
//!   [`draft_saved_toast`]).

use std::cell::RefCell;
use std::rc::Rc;

use domain::new_composer::{
    team_filter_pick, ComposerTab, ComposerTabKind, ComposerTabs, TeamFilter, NEW_COMPOSER,
};
use gpui::prelude::*;
use gpui::{div, px, AnyElement, App, SharedString, Window};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, ActiveTheme as _, Icon, Sizable as _};
use serde_json::{json, Value};

use crate::controls::WebControl as _;

/// THE Tabs' variant. `pill` until genUI's `quiet` (the sliding indicator)
/// lands in eui-core / eui-gpui; switching is this one line.
pub(crate) const TABS_VARIANT: &str = "pill";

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

/// THE Tabs' header list for `tabs` (each with its glyph).
fn tab_headers(tabs: &[&ComposerTab], icon: &dyn Fn(&ComposerTab) -> String) -> Vec<Value> {
    tabs.iter().map(|tab| json!({"label": tab.label, "value": tab.value, "icon": icon(tab)})).collect()
}

/// The top row's tabs as ONE genUI tree: the Tabs before the divider (Issue
/// and the agents), a vertical Separator, the Tabs after it (the devices);
/// both bound to `/tab`, so the one selected value lights exactly one
/// header. Pure.
pub(crate) fn tabs_tree(tabs: &ComposerTabs, icon: &dyn Fn(&ComposerTab) -> String) -> Value {
    let split = tabs.visible.iter().position(|tab| tab.separator_before).unwrap_or(tabs.visible.len());
    let (before, after): (Vec<&ComposerTab>, Vec<&ComposerTab>) = (tabs.visible[..split].iter().collect(), tabs.visible[split..].iter().collect());
    let one = |id: &str, headers: Vec<Value>| {
        json!({
            "id": id, "component": "Tabs",
            "props": {"tabs": headers, "value": {"@path": "/tab"}, "variant": TABS_VARIANT},
            "on": {"change": {"event": {"name": TABS_CHANGE}}},
            "style": {"flexShrink": 0},
        })
    };
    let mut children = vec![one("new-composer-tabs-main", tab_headers(&before, icon))];
    if !after.is_empty() {
        children.push(json!({"id": "new-composer-tabs-divider", "component": "Separator", "props": {"orientation": "vertical"}, "style": {"height": 16, "marginHorizontal": 4}}));
        children.push(one("new-composer-tabs-devices", tab_headers(&after, icon)));
    }
    json!({
        "id": NEW_COMPOSER.test_ids.tabs, "component": "Box",
        "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "minWidth": 0, "overflow": "hidden"},
        "children": children,
    })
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
pub(crate) fn tabs_element(key: &str, tree: Value, selected: String, on_pick: OnNewPick) -> AnyElement {
    let key = SharedString::from(format!("{key}-new-composer-tabs"));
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
                if let Ok(nested) = serde_json::from_value::<eui_core::types::NestedNode>(tree.clone()) {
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
        div().id(key.clone()).flex().min_w_0().overflow_hidden().child(view).into_any_element()
    })
    .into_any_element()
}

/// One team of the filter: id, name, avatar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FilterTeam {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
}

/// THE team filter's Select props: multiple, subtle; the All teams row
/// first (the default, the only checked row), then the teams under their
/// header, unchecked until picked. Pure.
pub(crate) fn team_filter_props(filter: &TeamFilter, teams: &[FilterTeam]) -> Value {
    let copy = &NEW_COMPOSER.copy;
    let all = &NEW_COMPOSER.team_filter.all_value;
    let mut options = vec![json!({"label": copy.all_teams, "value": all})];
    options.extend(teams.iter().map(|team| {
        let mut option = json!({"label": team.name, "value": team.id, "section": copy.teams});
        if let Some(image) = team.image.as_deref().filter(|image| !image.is_empty()) {
            option["image"] = json!(image);
        }
        option
    }));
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
pub(crate) fn team_filter_select(key: &str, filter: &TeamFilter, teams: &[FilterTeam], disabled: bool, on_set: Rc<dyn Fn(TeamFilter, &mut Window, &mut App)>) -> AnyElement {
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
    crate::select_host::SelectHost { key: id.clone(), element_id: id, props, mount: None, style: None, open: false, open_on_mount: false, on_change }.render()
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
pub(crate) fn top_row(key: &str, tabs: AnyElement, more: Option<AnyElement>, filter: Option<AnyElement>, end: Vec<AnyElement>) -> AnyElement {
    h_flex()
        .id(SharedString::from(format!("{key}-{}-top", NEW_COMPOSER.test_ids.root)))
        .w_full()
        .min_w_0()
        .items_center()
        .gap_1()
        .child(h_flex().flex_1().min_w_0().items_center().gap_1().overflow_hidden().child(tabs).children(more))
        .child(h_flex().flex_shrink_0().items_center().gap_0p5().children(filter).children(end))
        .into_any_element()
}

/// THE BOTTOM ROW's values: one line, each value ellipsizing, the row
/// clipping behind the action cluster (which the card pins right and never
/// shrinks, [`crate::composer::GlassComposer::fields`]).
pub(crate) fn bottom_row(key: &str, values: Vec<AnyElement>) -> AnyElement {
    h_flex()
        .id(SharedString::from(format!("{key}-{}", NEW_COMPOSER.test_ids.bottom_row)))
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_1()
        .overflow_x_scroll()
        .children(values.into_iter().map(|value| div().flex_shrink_0().min_w_0().child(value)))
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
pub(crate) fn draft_saved_toast(window: &mut Window, cx: &mut App) {
    let copy = &NEW_COMPOSER.copy;
    let toast = crate::toast::Toast::info(copy.draft_saved.clone()).action(copy.reopen.clone(), |window, cx| {
        crate::composer_dialog::open_new(window, cx, crate::navigation::ChatSeed::default());
    });
    crate::toast::show(toast, window, cx);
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

    /// The tabs: one tree, the divider between the agents and the devices,
    /// both halves bound to `/tab`, the variant behind [`TABS_VARIANT`].
    #[test]
    fn the_tabs_split_at_the_divider() {
        let tree = tabs_tree(&sample(), &|tab| tab.value.clone());
        let children = tree["children"].as_array().unwrap();
        assert_eq!(children.len(), 3);
        assert_eq!(children[0]["component"], "Tabs");
        assert_eq!(children[0]["props"]["variant"], TABS_VARIANT);
        assert_eq!(children[0]["props"]["value"], json!({"@path": "/tab"}));
        let labels: Vec<&str> = children[0]["props"]["tabs"].as_array().unwrap().iter().map(|t| t["label"].as_str().unwrap()).collect();
        assert_eq!(labels, ["Issue", "Assistant", "Builder"]);
        assert_eq!(children[1]["component"], "Separator");
        assert_eq!(children[2]["props"]["tabs"][0]["value"], "device:d1");
    }

    /// All teams is the default and the only checked row; the teams sit
    /// under their header.
    #[test]
    fn the_team_filter_checks_all_alone() {
        let teams = vec![
            FilterTeam { id: "t1".into(), name: "Erechnung".into(), image: None },
            FilterTeam { id: "t2".into(), name: "Exponential".into(), image: None },
            FilterTeam { id: "t3".into(), name: "Nova".into(), image: None },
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
