//! #EXP-2549 (Danny 2026-12-07, draft v2): SETTINGS IS ONE DIALOG ×4. The
//! spec is `fixtures/settings-nav.json` `dialog` (its `$comment`); the rules
//! are the domain mirror's ([`domain::settings_dialog`]: the groups, the
//! heads, the deep links, the search), never re-implemented here.
//!
//! [`SettingsDialog`] = the window's modal dialog over whatever it shows
//! (`Navigation::settings_open`): the genUI Dialog `size: panel` frame
//! (`eui_core::surface::panel_frame`: 860 × 600 growing with the window up
//! to 1200 × 860, capped inside a small window; the dialog fill, hairline, xl2
//! radius and shadow of the in-window dialogs over the dimmed scrim) holding
//! a Sidebar (256 wide): on the left the search Input over the nav (one
//! genUI Section per group, nav Rows, the open page's row selected; the
//! Team group's caption carries the team switcher), on the right the page:
//! [`SettingsView`] draws the head (h3 title + muted description) over the
//! existing pane. A ghost × top right; Escape and the scrim close it.
//!
//! SEARCH: typing replaces the pane with the results (`search_view`: the
//! index picks the pages): the head (`search_head` over what the pages
//! really show), then one Section per page with matches in nav order
//! (caption = the page's label, its action Open), holding THE PAGE ITSELF
//! in filter mode ([`super::filter`]: its matching rows, live controls and
//! all); a page showing nothing hides its band; nothing at all = the list
//! EmptyState.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    actions, div, px, AnyWindowHandle, App, AppContext as _, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, KeyBinding, MouseButton, ParentElement as _, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, WeakEntity, Window,
};
use gpui_component::{button::{Button, ButtonVariants as _}, ActiveTheme as _, ElementExt as _, Sizable as _};
use serde_json::{json, Value};

use domain::settings_dialog as sd;
use eui_gpui::binding::Binding;
use eui_gpui::host::{ActionEvent, HostPlugin, InputEvent};
use eui_gpui::view::SurfaceView;

use super::{is_owner, shell::PageHead, SettingsSection, SettingsView};
use crate::navigation::Navigation;
use crate::sidebar::RailShared;

/// The platform the domain rules see.
pub(crate) const PLATFORM: &str = "desktop";

const CONTEXT: &str = "SettingsDialog";

/// The dialog's layer (the `Shell` defers it here, under the in-window
/// dialogs at 9). gpui PAINTS deferred layers by priority, so a document
/// drawn inside it opens its Menus and Popovers from here up
/// (`SurfaceViewOptions::layer_priority`): at 0 they painted UNDER the
/// panel.
pub(crate) const LAYER_PRIORITY: usize = 8;

actions!(settings_dialog, [CloseSettingsDialog]);

/// Escape closes the dialog (the panel's key context).
pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", CloseSettingsDialog, Some(CONTEXT))]);
}

// ---------------------------------------------------------------------------
// Pages ⇄ sections
// ---------------------------------------------------------------------------

/// The section a dialog page id opens (`device:<id>` = that device's page).
pub(crate) fn section_for_page(id: &str) -> Option<SettingsSection> {
    use SettingsSection as S;
    if let Some(device) = sd::device_page_device(id) {
        return Some(S::Device(device.to_string()));
    }
    Some(match id {
        "account" => S::Account,
        "assistant" => S::Voice,
        "model-jobs" => S::ModelJobs,
        "notifications" => S::Notifications,
        "security" => S::ApiKeys,
        "device" => S::ThisDevice,
        "ci-runner" => S::CiRunner,
        "models" => S::Models,
        "coding-clis" => S::AgentClis,
        "tools" => S::Tools,
        "worktrees" => S::LocalRepos,
        "sessions" => S::Sessions,
        "general" => S::General,
        "members" => S::Members,
        "issues" => S::Issues,
        "labels" => S::Labels,
        "statuses" => S::Statuses,
        "repositories" => S::Repositories,
        "prompts" => S::Prompts,
        "mcp" => S::Mcp,
        "skills" => S::Skills,
        "widget" => S::Widget,
        "storage" => S::Storage,
        "all-boards" | "boards" => S::AllBoards,
        "agents" => S::Agents,
        "about" => S::About,
        _ => return None,
    })
}

/// The nav row `section` lights: a sub-page lights its page's row; `None`
/// = no row (the agents list, a team agent, an app). `assistant` = the
/// viewer's Assistant's agent id (its page IS the Assistant row's).
pub(crate) fn page_for_section(section: &SettingsSection, assistant: Option<&str>) -> Option<String> {
    use SettingsSection as S;
    let page = match section {
        S::Account => "account",
        S::Voice => "assistant",
        S::ModelJobs => "model-jobs",
        S::Notifications => "notifications",
        S::ApiKeys => "security",
        S::ThisDevice => "device",
        S::CiRunner => "ci-runner",
        S::Models => "models",
        S::AgentClis => "coding-clis",
        S::Tools => "tools",
        S::LocalRepos => "worktrees",
        S::Sessions => "sessions",
        S::General => "general",
        S::Members => "members",
        S::Issues => "issues",
        S::Labels => "labels",
        S::Statuses => "statuses",
        S::Repositories | S::Repository(_) => "repositories",
        S::Prompts | S::Prompt(_) | S::NewPrompt => "prompts",
        S::Mcp | S::McpActivity => "mcp",
        S::Skills | S::Skill(_) | S::NewSkill => "skills",
        S::Widget => "widget",
        S::Storage => "storage",
        S::AllBoards | S::Board(_) => "all-boards",
        S::About => "about",
        S::Device(id) => return Some(sd::device_page_id(id)),
        S::Agent(id) if assistant == Some(id.as_str()) => "assistant",
        S::Agents | S::Agent(_) | S::NewAgent | S::App(_) => return None,
    };
    Some(page.to_string())
}

/// The page whose head `section` shows (a team agent's: the agents list's).
fn head_page(section: &SettingsSection, assistant: Option<&str>) -> Option<String> {
    page_for_section(section, assistant)
        .or_else(|| matches!(section, SettingsSection::Agents | SettingsSection::Agent(_) | SettingsSection::NewAgent).then(|| "agents".to_string()))
}

/// A deep link's `<sub>` inside `page`: that page's own sub-page.
pub(crate) fn sub_section(page: &str, sub: &str, team_id: Option<&str>, cx: &App) -> Option<SettingsSection> {
    use SettingsSection as S;
    let first = sub.split('/').next().filter(|first| !first.is_empty())?;
    match page {
        "all-boards" => {
            let collections = sync::Store::try_global(cx)?.collections();
            let boards = team_id.map(|team| collections.boards_in_team(team, cx)).unwrap_or_default();
            let board = boards.iter().find(|board| board.id == first || board.slug.as_deref().is_some_and(|slug| slug.eq_ignore_ascii_case(first)));
            Some(S::Board(board.map(|board| board.id.clone()).unwrap_or_else(|| first.to_string())))
        }
        "prompts" => Some(if first == "new" { S::NewPrompt } else { S::Prompt(first.to_string()) }),
        "skills" => Some(if first == "new" { S::NewSkill } else { S::Skill(first.to_string()) }),
        "agents" => Some(if first == "new" { S::NewAgent } else { S::Agent(first.to_string()) }),
        "mcp" if first == "activity" => Some(S::McpActivity),
        "repositories" => Some(S::Repository(first.to_string())),
        _ => None,
    }
}

/// A team menu › Settings: the team's first visible team page.
pub(crate) fn first_team_section(owner: bool) -> SettingsSection {
    sd::tables::GROUPS
        .iter()
        .find(|group| group.id == "team")
        .and_then(|group| group.items.iter().find(|id| sd::page_visible(id, PLATFORM, owner, false)))
        .and_then(|id| section_for_page(id))
        .unwrap_or(SettingsSection::Members)
}

/// A device's gear: its own = This device › General, another = its page.
/// `device_id` = a `devices` row id or a steer id; empty = this device.
pub(crate) fn device_section(device_id: &str, cx: &App) -> SettingsSection {
    if crate::device_page::is_this_device_id(device_id, cx) {
        return SettingsSection::ThisDevice;
    }
    let row = crate::entity_preview::find_device(device_id, cx).map(|row| row.id);
    SettingsSection::Device(row.unwrap_or_else(|| device_id.to_string()))
}

/// The viewer's Assistant's agent id.
fn assistant_id(nav: &Entity<Navigation>, cx: &App) -> Option<String> {
    let team = crate::navigation::settings_team_id(nav, cx);
    crate::session_data::my_assistant_anywhere(team.as_deref(), cx).map(|agent| agent.id)
}

/// The head `section` shows (`settings-nav.json` `dialog` `pages`).
pub(crate) fn page_head_for(section: &SettingsSection, nav: &Entity<Navigation>, cx: &App) -> PageHead {
    let assistant = assistant_id(nav, cx);
    let Some(page) = head_page(section, assistant.as_deref()) else { return PageHead::default() };
    let team = crate::navigation::settings_team_id(nav, cx).and_then(|team| team_name(&team, cx));
    let device = this_device_name(cx);
    let device_name = sd::device_page_device(&page).map(|id| crate::device_page::device_title(id, cx).to_string());
    let icon = sd::device_page_device(&page).and_then(|id| crate::entity_preview::find_device(id, cx)).map(|row| device_icon(&row, cx).to_string());
    PageHead { head: sd::page_head(&page, team.as_deref(), Some(device.as_str()), device_name.as_deref()), icon }
}

/// THIS device's name: its synced row's, else the OS hostname (a capture
/// that never registers; the row not synced yet).
fn this_device_name(cx: &App) -> String {
    if crate::device_page::this_device_row_id(cx).is_some() {
        return crate::device_page::device_title("", cx).to_string();
    }
    static HOST: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HOST.get_or_init(api::users::hostname).clone()
}

fn team_name(team_id: &str, cx: &App) -> Option<String> {
    sync::Store::try_global(cx)?.collections().teams.read(cx).get(team_id).map(|team| team.name.clone())
}

// ---------------------------------------------------------------------------
// The nav model (pure: the tests replay it)
// ---------------------------------------------------------------------------

/// Who looks: the inputs of [`nav_model`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ViewerData {
    pub(crate) owner: bool,
    /// THIS device (row id, name).
    pub(crate) this_device: Option<(String, String)>,
    /// The viewer's own devices (row id, name, icon), in the devices list's
    /// order (this one included: the groups drop it).
    pub(crate) devices: Vec<(String, String, String)>,
    /// The viewer's teams (id, name), the switcher's order.
    pub(crate) teams: Vec<(String, String)>,
    /// The dialog's team.
    pub(crate) team: Option<String>,
}

impl ViewerData {
    fn viewer(&self) -> sd::Viewer<'_> {
        sd::Viewer {
            platform: PLATFORM,
            is_owner: self.owner,
            is_cloud: false,
            device: self.this_device.as_ref().map(|(id, name)| (id.as_str(), name.as_str())),
            devices: self.devices.iter().map(|(id, name, _)| (id.as_str(), name.as_str())).collect(),
            teams: self.teams.iter().map(|(id, _)| id.as_str()).collect(),
        }
    }
}

/// One nav row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NavRow {
    pub(crate) page: String,
    pub(crate) label: String,
    pub(crate) icon: String,
    pub(crate) lit: bool,
}

/// One nav group (a Section).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NavGroup {
    pub(crate) id: &'static str,
    pub(crate) label: Option<String>,
    pub(crate) switcher: bool,
    pub(crate) rows: Vec<NavRow>,
}

/// THE nav for `data`, `lit` = the open page's row (None while searching).
pub(crate) fn nav_model(data: &ViewerData, lit: Option<&str>) -> Vec<NavGroup> {
    sd::groups(&data.viewer())
        .into_iter()
        .map(|group| {
            let switcher = sd::tables::GROUPS.iter().any(|spec| spec.id == group.id && spec.switcher);
            let rows = group
                .items
                .iter()
                .map(|page| {
                    let (label, icon) = match sd::device_page_device(page) {
                        Some(id) => {
                            let device = data.devices.iter().find(|(row, _, _)| row == id);
                            (device.map(|(_, name, _)| name.clone()).unwrap_or_default(), device.map(|(_, _, icon)| icon.clone()).unwrap_or_else(|| "ui-device".to_string()))
                        }
                        None => {
                            let spec = sd::page(page);
                            (spec.map(|p| p.label).unwrap_or_default().to_string(), spec.map(|p| p.icon).unwrap_or_default().to_string())
                        }
                    };
                    NavRow { page: page.clone(), label, icon, lit: lit == Some(page.as_str()) }
                })
                .collect();
            NavGroup { id: group.id, label: group.label, switcher, rows }
        })
        .collect()
}

/// The nav's metrics as the IDE lays it out (16 px rem): a nav Row's
/// pitch, a caption's band and the 4 px between groups.
const NAV_ROW_H: f32 = 48.;
const NAV_CAPTION_H: f32 = 32.;
const NAV_GROUP_GAP: f32 = 4.;

/// Where the lit row starts in the nav column (an estimate off the
/// metrics; `None` = no row lit).
fn lit_row_top(groups: &[NavGroup]) -> Option<f32> {
    let mut y = 0.;
    for group in groups {
        if group.label.is_some() {
            y += NAV_CAPTION_H;
        }
        for row in &group.rows {
            if row.lit {
                return Some(y);
            }
            y += NAV_ROW_H;
        }
        y += NAV_GROUP_GAP;
    }
    None
}

/// A node id from a page id (`device:<id>` has a colon).
fn node_key(page: &str) -> String {
    page.replace(':', "_")
}

/// The nav's genUI tree: one Section per group (a caption or none) of nav
/// Rows; the Team group's caption trails the team switcher (an inline
/// Select of the viewer's teams).
pub(crate) fn nav_tree(groups: &[NavGroup], teams: &[(String, String)], team: Option<&str>) -> Value {
    let ids = &sd::tables::test_ids::NAV_ROW;
    let sections: Vec<Value> = groups
        .iter()
        .map(|group| {
            let rows: Vec<Value> = group
                .rows
                .iter()
                .map(|row| {
                    json!({"id": format!("{ids}-{}", node_key(&row.page)), "component": "Row",
                        "props": {"title": row.label, "icon": row.icon, "selected": row.lit, "pressable": true, "chevron": "none"},
                        "on": {"press": {"event": {"name": "pick", "context": {"key": row.page}}}}})
                })
                .collect();
            let mut section = json!({"id": format!("settings-group-{}", group.id), "component": "Section", "props": {}, "children": rows});
            if let Some(label) = &group.label {
                section["props"]["title"] = json!(label);
            }
            if group.switcher {
                let options: Vec<Value> = teams.iter().map(|(id, name)| json!({"label": name, "value": id})).collect();
                section["slots"] = json!({"trailing": {"id": sd::tables::test_ids::SWITCHER, "component": "Select",
                    "props": {"name": "team", "value": team.unwrap_or_default(), "triggerVariant": "inline", "options": options},
                    "@accessibility": {"label": "Team"},
                    "on": {"change": {"event": {"name": "team"}}}}});
            }
            section
        })
        .collect();
    // The web's tree (`settings-dialog.tsx` `wideTree`): the groups sit in
    // a genUI Sidebar's `sidebar` slot, which draws them as THE nav (flat
    // Rows, a pill on the selected one, captions as plain muted text),
    // never as settings cards. The main part stays empty: the page is the
    // host's pane beside this column.
    json!({"id": "settings-shell", "component": "Sidebar", "props": {"width": sd::tables::SIDEBAR_WIDTH, "collapseBelow": "never"},
        "slots": {"sidebar": {"id": sd::tables::test_ids::NAV, "component": "Box",
            "style": {"display": "flex", "flexDirection": "column", "gap": 4, "paddingHorizontal": 12, "paddingBottom": 12},
            "children": sections}},
        "children": []})
}

/// The nav's theme: its Sidebar paints no ground. gpui clips to a rectangle, so
/// the panel's rounded corner is the scroll box's own (the same `$color.card`).
fn nav_theme() -> Option<std::sync::Arc<eui_core::theme::ResolvedTheme>> {
    let mut theme = eui_core::themes::builtin_theme(crate::exponential_ui_host::THEME_ID)?;
    let rules = std::sync::Arc::make_mut(&mut theme).recipes.get_mut("Sidebar").and_then(|parts| parts.get_mut("sidebar"));
    for rule in rules.into_iter().flatten() {
        if let Some(ground) = rule.style.get_mut("backgroundColor") {
            *ground = json!("#00000000");
        }
    }
    Some(theme)
}

/// The search field's tree.
fn search_tree() -> Value {
    json!({"id": "settings-search-box", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%", "padding": 12, "paddingBottom": 4},
        "children": [{"id": sd::tables::test_ids::SEARCH, "component": "Input", "@accessibility": {"label": sd::tables::search::PLACEHOLDER},
            "props": {"label": "", "name": "q", "type": "search", "placeholder": sd::tables::search::PLACEHOLDER, "variant": "box", "size": "sm"}}]})
}

/// One band of the results pane (`searchCases[].view.sections`): the page
/// in filter mode under its caption (the page's label) and Open.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ResultBand {
    pub(crate) page: String,
    pub(crate) title: String,
    pub(crate) action: String,
    /// The band's node id (`testIds.resultGroup`-<page>).
    pub(crate) id: String,
    /// The index's matching rows (the count until the page has drawn).
    pub(crate) index_rows: usize,
    /// The rows the page shows in filter mode (`None` = not drawn yet;
    /// `Some(0)` = no match after all: the band hides).
    pub(crate) shown: Option<usize>,
}

/// THE results of `query` for `data` (`search_view`: the pages with
/// matches over the index, in nav order); `None` = no search.
pub(crate) fn results_bands(query: &str, data: &ViewerData) -> Option<(sd::SearchView, Vec<ResultBand>)> {
    let viewer = data.viewer();
    let view = sd::search_view(query, &viewer)?;
    let index: std::collections::HashMap<String, usize> = sd::search(query, &viewer).into_iter().map(|(page, rows)| (page, rows.len())).collect();
    let bands = view
        .sections
        .iter()
        .map(|section| ResultBand {
            page: section.page.clone(),
            title: section.title.clone(),
            action: section.action.to_string(),
            id: section.id.clone(),
            index_rows: index.get(&section.page).copied().unwrap_or_default(),
            shown: None,
        })
        .collect();
    Some((view, bands))
}

/// The Embed a band draws its page in.
fn pane_slot_id(band_id: &str) -> String {
    band_id.replacen(sd::tables::test_ids::RESULT_GROUP, "settings-search-pane", 1)
}

/// The results pane's tree (web `wideTree` + `resultBody`): the head
/// (`search_head` over what the pages really show), the list EmptyState
/// when nothing shows, then one Section per page (caption = its label,
/// action Open) holding the PAGE (the host's view in an Embed, drawn in
/// filter mode); a band whose page shows nothing hides.
pub(crate) fn results_tree(query: &str, bands: &[ResultBand]) -> Value {
    let shown: Vec<&ResultBand> = bands.iter().filter(|band| band.shown != Some(0)).collect();
    let rows: usize = shown.iter().map(|band| band.shown.unwrap_or(band.index_rows)).sum();
    let (title, caption) = sd::search_head(query, rows, shown.len());
    let none = shown.is_empty();
    let mut head = vec![json!({"id": "settings-search-title", "component": "Heading", "props": {"text": title, "level": "h3"}})];
    if !none {
        head.push(json!({"id": "settings-search-caption", "component": "Text", "props": {"text": caption, "variant": "muted"}}));
    }
    let mut children = vec![json!({"id": "settings-search-head", "component": "Stack", "props": {"direction": "vertical", "gap": "xs"}, "children": head})];
    if none {
        let empty = sd::tables::search::EMPTY.replace("{query}", query.trim());
        children.push(json!({"id": "settings-search-empty", "component": "EmptyState", "props": {"icon": "nav-search", "title": empty, "size": "list"}}));
    }
    for band in bands {
        children.push(json!({"id": band.id, "component": "Section", "visible": band.shown != Some(0),
            "props": {"title": band.title, "actionLabel": band.action},
            "on": {"action": {"event": {"name": "open", "context": {"key": band.page}}}},
            "children": [{"id": pane_slot_id(&band.id), "component": "Embed", "props": {"surface": {}}, "style": {"width": "100%"}}]}));
    }
    json!({"id": sd::tables::test_ids::RESULTS, "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%", "minWidth": 0, "paddingVertical": 28, "paddingHorizontal": 32, "gap": 24},
        "children": children})
}

/// One results band's page as the results document's host draws it.
struct ResultSlot {
    page: String,
    slot_id: String,
    build: super::shell::PaneBuild,
    filter: Rc<super::filter::PageFilter>,
    height: std::cell::Cell<f32>,
    shown: std::cell::Cell<Option<usize>>,
}

/// The bands' pages for the results document's Embeds, and the dialog to
/// redraw when what a page shows moved.
#[derive(Default)]
struct ResultSlots {
    slots: RefCell<Vec<Rc<ResultSlot>>>,
    dialog: std::cell::Cell<Option<gpui::EntityId>>,
}

impl ResultSlots {
    fn find(&self, component_id: &str) -> Option<Rc<ResultSlot>> {
        self.slots.borrow().iter().find(|slot| component_id.ends_with(slot.slot_id.as_str())).cloned()
    }

    /// The page in filter mode.
    fn element(slot: &ResultSlot, window: &mut Window, cx: &mut App) -> gpui::AnyElement {
        super::filter::FilterScope::new(slot.filter.clone(), (slot.build)(window, cx)).into_any_element()
    }

    /// Lay `slot`'s page out at `width` in filter mode: its height and what
    /// it shows (a change redraws the dialog: the head counts it, a page
    /// showing nothing hides its band). `true` = the height moved.
    fn measure(&self, slot: &ResultSlot, width: f32, window: &mut Window, cx: &mut App) -> bool {
        slot.filter.reset();
        let element = Self::element(slot, window, cx);
        let height = crate::chat_tab_transcript::measure(element, width, window, cx);
        let shown = Some(slot.filter.shown());
        if slot.shown.replace(shown) != shown {
            if let Some(dialog) = self.dialog.get() {
                cx.notify(dialog);
            }
        }
        let old = slot.height.replace(height);
        (old - height).abs() > 0.01
    }
}

// ---------------------------------------------------------------------------
// The dialog
// ---------------------------------------------------------------------------

/// What the dialog's documents send.
#[derive(Clone, Debug)]
enum DialogEvent {
    Query(String),
    Pick(String),
    Team(String),
    Open(String),
}

/// The documents' plugin: the IDE's, plus the dialog's events.
struct DialogPlugin {
    inner: crate::exponential_ui_host::IdePlugin,
    dialog: Rc<RefCell<Option<WeakEntity<SettingsDialog>>>>,
    window: AnyWindowHandle,
    /// The results document's: the pages its bands' Embeds draw.
    results: Option<Rc<ResultSlots>>,
}

impl DialogPlugin {
    fn send(&self, event: DialogEvent, cx: &mut App) {
        let Some(dialog) = self.dialog.borrow().clone() else { return };
        let window = self.window;
        // Deferred: the document is mid-update.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = dialog.update(cx, |dialog, cx| dialog.handle(event, window, cx));
            });
        });
    }
}

impl HostPlugin for DialogPlugin {
    fn icon(&self, name: &str) -> Option<SharedString> {
        self.inner.icon(name)
    }

    fn on_unknown(&self, node: &eui_core::surface::PlacedNode) {
        self.inner.on_unknown(node)
    }

    fn host_leaf_height(&self, component_id: &str, _width: f32, _window: &mut Window, _cx: &mut App) -> Option<f32> {
        self.results.as_ref()?.find(component_id).map(|slot| slot.height.get())
    }

    fn host_leaf_prepaint(&self, component_id: &str, width: f32, window: &mut Window, cx: &mut App) -> bool {
        let Some(results) = self.results.as_ref() else { return false };
        let Some(slot) = results.find(component_id) else { return false };
        results.measure(&slot, width, window, cx)
    }

    fn host_leaf(&self, component_id: &str, window: &mut Window, cx: &mut App) -> Option<gpui::AnyElement> {
        let slot = self.results.as_ref()?.find(component_id)?;
        Some(ResultSlots::element(&slot, window, cx))
    }

    fn on_input(&self, event: &InputEvent, cx: &mut App) {
        if event.component_id.ends_with(sd::tables::test_ids::SEARCH) {
            self.send(DialogEvent::Query(event.value.as_str().unwrap_or_default().to_string()), cx);
        }
    }

    fn on_action(&self, event: &ActionEvent, cx: &mut App) {
        let key = event.context.get("key").and_then(Value::as_str).map(str::to_string);
        match (event.name.as_str(), key) {
            ("pick", Some(key)) => self.send(DialogEvent::Pick(key), cx),
            ("open", Some(key)) => self.send(DialogEvent::Open(key), cx),
            // #FEED-247: the popup's open / close fires `change` too.
            ("team", _) => {
                if let Some(team) = event.payload.as_ref().and_then(|payload| super::doc::picked_value(payload)) {
                    self.send(DialogEvent::Team(team.to_string()), cx);
                }
            }
            _ => self.inner.on_action(event, cx),
        }
    }
}

/// The window's Settings dialog (drawn by the `Shell` while
/// `Navigation::settings_open`).
pub(crate) struct SettingsDialog {
    nav: Entity<Navigation>,
    shared: Entity<RailShared>,
    /// The page engine (the right pane: head + the section's pane).
    pane: Entity<SettingsView>,
    search: Entity<SurfaceView>,
    nav_view: Entity<SurfaceView>,
    nav_shown: Option<Value>,
    results: Entity<SurfaceView>,
    results_shown: Option<Value>,
    /// The results' pages (the results document's Embeds) and the query
    /// their counts belong to.
    result_slots: Rc<ResultSlots>,
    result_query: String,
    query: String,
    search_binding: Entity<Binding<Value>>,
    search_plugin: Rc<dyn HostPlugin>,
    nav_scroll: ScrollHandle,
    /// The lit page the nav last scrolled for, and whether the nav's own
    /// press lit it (then it is in view already).
    nav_scrolled_for: Option<String>,
    picked_in_nav: bool,
    results_scroll: ScrollHandle,
    focus: FocusHandle,
    was_open: bool,
    _bindings: Vec<Entity<Binding<Value>>>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsDialog {
    pub(crate) fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let nav = crate::navigation::nav_for_window(window, cx);
        let shared = crate::sidebar::rail_shared_for_window(window, cx);
        let pane = cx.new(|cx| SettingsView::new(window, cx));
        let slot: Rc<RefCell<Option<WeakEntity<SettingsDialog>>>> = Rc::new(RefCell::new(Some(cx.weak_entity())));
        let handle = window.window_handle();
        let plugin = || -> Rc<dyn HostPlugin> { Rc::new(DialogPlugin { inner: super::doc::ide_plugin(), dialog: slot.clone(), window: handle, results: None }) };
        let result_slots = Rc::new(ResultSlots::default());
        result_slots.dialog.set(Some(cx.entity_id()));
        let binding = |cx: &mut gpui::Context<Self>, path: &str| {
            let path = path.to_string();
            cx.new(|_| Binding::new(path, Value::Null, |state: &Value, _| state.clone()))
        };
        let (search_binding, nav_binding, results_binding) = (binding(cx, "/search"), binding(cx, "/nav"), binding(cx, "/results"));
        let search_plugin = plugin();
        let search = super::doc::mount_with("settings-dialog-search", search_tree(), &search_binding, search_plugin.clone(), false, window, cx);
        let nav_view = super::doc::mount_with("settings-dialog-nav", nav_tree(&[], &[], None), &nav_binding, plugin(), true, window, cx);
        nav_view.update(cx, |view, cx| view.set_theme(nav_theme(), cx));
        let results_plugin: Rc<dyn HostPlugin> = Rc::new(DialogPlugin { inner: super::doc::ide_plugin(), dialog: slot.clone(), window: handle, results: Some(result_slots.clone()) });
        let results = super::doc::mount_with("settings-dialog-results", results_tree("", &[]), &results_binding, results_plugin, true, window, cx);
        let mut subscriptions = vec![
            cx.observe(&nav, |this, nav, cx| {
                // Closed: the next open takes the keyboard again.
                if !nav.read(cx).settings_open {
                    this.was_open = false;
                }
                cx.notify();
            }),
            cx.observe(&shared, |_, _, cx| cx.notify()),
        ];
        if let Some(store) = sync::Store::try_global(cx) {
            let collections = store.collections().clone();
            for observe in [
                cx.observe(&collections.teams, |_, _, cx| cx.notify()),
                cx.observe(&collections.team_members, |_, _, cx| cx.notify()),
                cx.observe(&collections.devices, |_, _, cx| cx.notify()),
                cx.observe(&collections.agents, |_, _, cx| cx.notify()),
            ] {
                subscriptions.push(observe);
            }
        }
        Self {
            nav,
            shared,
            pane,
            search,
            nav_view,
            nav_shown: None,
            results,
            results_shown: None,
            result_slots,
            result_query: String::new(),
            query: String::new(),
            search_binding: search_binding.clone(),
            search_plugin,
            nav_scroll: ScrollHandle::new(),
            nav_scrolled_for: None,
            picked_in_nav: false,
            results_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            was_open: false,
            _bindings: vec![search_binding, nav_binding, results_binding],
            _subscriptions: subscriptions,
        }
    }

    fn handle(&mut self, event: DialogEvent, window: &mut Window, cx: &mut gpui::Context<Self>) {
        match event {
            DialogEvent::Query(query) => {
                if self.query != query {
                    self.query = query;
                    self.results_scroll.set_offset(gpui::point(px(0.), px(0.)));
                    cx.notify();
                }
            }
            DialogEvent::Pick(page) => {
                self.picked_in_nav = true;
                if let Some(section) = section_for_page(&page) {
                    crate::sidebar::select_settings_section(window, cx, section);
                }
                self.clear_search(window, cx);
            }
            DialogEvent::Open(page) => {
                if let Some(section) = section_for_page(&page) {
                    crate::sidebar::select_settings_section(window, cx, section);
                }
                self.clear_search(window, cx);
            }
            DialogEvent::Team(team) => self.switch_team(team, window, cx),
        }
    }

    /// Clearing the field returns to the page that was open.
    fn clear_search(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.query.is_empty() {
            return;
        }
        self.query.clear();
        // A fresh field (the core keeps a host-owned field's text across a
        // reset of its own).
        self.search = super::doc::mount_with("settings-dialog-search", search_tree(), &self.search_binding, self.search_plugin.clone(), false, window, cx);
        cx.notify();
    }

    /// The switcher: every team page re-scopes to `team`; the open team page
    /// stays when that team shows it, else the team's first visible page.
    fn switch_team(&mut self, team: String, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.nav.update(cx, |nav, cx| {
            if nav.settings_team.as_deref() != Some(team.as_str()) {
                nav.settings_team = Some(team.clone());
                cx.notify();
            }
        });
        let owner = is_owner(cx, &team);
        let section = self.shared.read(cx).settings_section();
        let team_pages = sd::tables::GROUPS.iter().find(|group| group.id == "team").map(|group| group.items).unwrap_or(&[]);
        let page = page_for_section(&section, None);
        let team_page = page.as_deref().filter(|page| team_pages.contains(page));
        if let Some(page) = team_page {
            let visible = sd::page_visible(page, PLATFORM, owner, false);
            // A sub-page (a board, a prompt) belongs to the old team: back
            // to its page.
            let next = if visible { section_for_page(page) } else { Some(first_team_section(owner)) };
            if let Some(next) = next.filter(|next| *next != section) {
                crate::sidebar::select_settings_section(window, cx, next);
            }
        }
    }

    /// The results pane for the query now: the bands' pages (built off the
    /// page engine, each in filter mode) handed to the document's Embeds,
    /// and its tree with what the pages showed so far.
    fn results_tree_now(&mut self, data: &ViewerData, window: &mut Window, cx: &mut gpui::Context<Self>) -> Value {
        let Some((_, mut bands)) = results_bands(&self.query, data) else { return results_tree(&self.query, &[]) };
        // Only a page this dialog draws can show its rows.
        bands.retain(|band| section_for_page(&band.page).is_some());
        // A new query counts afresh.
        if self.result_query != self.query {
            self.result_query = self.query.clone();
            self.result_slots.slots.borrow_mut().clear();
        }
        let previous: Vec<Rc<ResultSlot>> = self.result_slots.slots.borrow().clone();
        let mut slots = Vec::with_capacity(bands.len());
        for band in &mut bands {
            let Some(section) = section_for_page(&band.page) else { continue };
            let build = self.pane.update(cx, |pane, cx| pane.pane_for(&section, window, cx));
            let label = sd::page(&band.page).map(|page| page.label).unwrap_or_default();
            let before = previous.iter().find(|slot| slot.page == band.page);
            band.shown = before.and_then(|slot| slot.shown.get());
            slots.push(Rc::new(ResultSlot {
                page: band.page.clone(),
                slot_id: pane_slot_id(&band.id),
                build,
                filter: super::filter::PageFilter::of(&self.query, label, cx),
                height: std::cell::Cell::new(before.map(|slot| slot.height.get()).unwrap_or_default()),
                shown: std::cell::Cell::new(band.shown),
            }));
        }
        *self.result_slots.slots.borrow_mut() = slots;
        results_tree(&self.query, &bands)
    }

    fn close(window: &mut Window, cx: &mut App) {
        crate::navigation::close_settings_dialog(window, cx);
    }

    /// Who looks, off the synced rows.
    fn viewer_data(&self, cx: &App) -> ViewerData {
        let team = crate::navigation::settings_team_id(&self.nav, cx);
        let owner = team.as_deref().is_some_and(|team| is_owner(cx, team));
        let this_id = crate::device_page::this_device_row_id(cx);
        let this_name = this_device_name(cx);
        let Some(store) = sync::Store::try_global(cx) else {
            return ViewerData { owner, this_device: Some((this_id.unwrap_or_default(), this_name)), team, ..Default::default() };
        };
        let collections = store.collections();
        let teams = collections.teams_sorted(cx).into_iter().map(|team| (team.id, team.name)).collect();
        let me = crate::queries::active_account(cx).map(|account| account.user_id);
        let rows: Vec<domain::rows::DeviceRow> = collections.devices.read(cx).iter().filter(|row| !row.is_space() && me.is_some() && row.user_id == me).cloned().collect();
        let inputs: Vec<domain::sidebar_tree::SidebarDeviceInput> = rows
            .iter()
            .map(|row| domain::sidebar_tree::SidebarDeviceInput {
                id: row.id.clone(),
                name: row.label.clone().filter(|label| !label.trim().is_empty()).unwrap_or_else(|| "Device".into()),
                mine: true,
                online: false,
                shared_team_ids: Vec::new(),
            })
            .collect();
        let devices = domain::sidebar_tree::sidebar_device_rows(&inputs, &[])
            .into_iter()
            .filter_map(|out| {
                let row = rows.iter().find(|row| row.id == out.id)?;
                let input = inputs.iter().find(|input| input.id == out.id)?;
                Some((row.id.clone(), input.name.clone(), device_icon(row, cx).to_string()))
            })
            .collect();
        ViewerData { owner, this_device: Some((this_id.unwrap_or_default(), this_name)), devices, teams, team }
    }
}

/// A device row's nav icon: the device's own (`deviceIcon`: the owner's
/// pick, else the kind's default), exactly as the sidebar's device rows.
fn device_icon(row: &domain::rows::DeviceRow, cx: &App) -> &'static str {
    if crate::cloud_device::CloudDeviceSource::view(row, cx).is_some() {
        return crate::cloud_device::kind_glyph_name();
    }
    if row.is_phone() && row.icon.is_none() {
        return domain::cloud_device::kind_icon("phone");
    }
    crate::icons::device_icon_name(row.icon.as_deref(), row.is_server())
}

impl Render for SettingsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "SettingsDialog").entered();
        let open = self.nav.read(cx).settings_open;
        if !open {
            self.was_open = false;
            return div().into_any_element();
        }
        if !self.was_open {
            // Entering Settings refetches the Personal panes' server reads
            // and takes the keyboard (Escape).
            self.was_open = true;
            self.pane.update(cx, |pane, cx| pane.mark_personal_stale(cx));
            // It opens on the page (the gear: the one last open), never on
            // an old search.
            self.clear_search(window, cx);
            // Next frame: the press that opened it may have moved the
            // focus in this one (gpui allows one focus change per frame).
            let focus = self.focus.clone();
            window.on_next_frame(move |window, cx| window.focus(&focus, cx));
        }

        // The nav (rebuilt only when it changed: the switcher keeps its
        // popup across frames).
        let data = self.viewer_data(cx);
        let searching = !sd::search_words(&self.query).is_empty();
        let assistant = assistant_id(&self.nav, cx);
        let lit = (!searching).then(|| page_for_section(&self.shared.read(cx).settings_section(), assistant.as_deref())).flatten();
        let groups = nav_model(&data, lit.as_deref());
        // The lit row in view: a page opened from outside the nav (the
        // gear, a link, a team menu) may sit below the fold.
        if lit.is_some() && lit != self.nav_scrolled_for {
            let viewport = f32::from(self.nav_scroll.bounds().size.height);
            let max = f32::from(self.nav_scroll.max_offset().y);
            if self.picked_in_nav && self.nav_scrolled_for.is_some() {
                self.picked_in_nav = false;
                self.nav_scrolled_for = lit.clone();
            } else if viewport > 0. && lit_row_top(&groups).is_some_and(|top| top + NAV_ROW_H <= viewport + max) {
                // Laid out: scroll now (before that a set offset clamps
                // to nothing).
                self.picked_in_nav = false;
                if let Some(top) = lit_row_top(&groups) {
                    let offset = if top + NAV_ROW_H > viewport { (top - viewport / 3.).clamp(0., max) } else { 0. };
                    self.nav_scroll.set_offset(gpui::point(px(0.), px(-offset)));
                }
                self.nav_scrolled_for = lit.clone();
            } else {
                let entity = cx.entity();
                window.on_next_frame(move |_, cx| entity.update(cx, |_, cx| cx.notify()));
            }
        }
        let tree = nav_tree(&groups, &data.teams, data.team.as_deref());
        if self.nav_shown.as_ref() != Some(&tree) {
            self.nav_shown = Some(tree.clone());
            if let Ok(tree) = serde_json::from_value(tree) {
                self.nav_view.update(cx, |view, cx| {
                    view.set_nested(tree, cx);
                });
            }
        }

        // The genUI theme's tokens: the Sidebar slot's `$color.card` wash,
        // its `$color.border` rule.
        let (sidebar_border, sidebar_bg, muted) = (theme::genui::color("border"), theme::genui::color("card"), cx.theme().muted_foreground);
        let viewport = window.viewport_size();
        // #EXP-2624: the genUI panel's frame, growing with the window.
        let (width, height) = eui_core::surface::panel_frame(f32::from(viewport.width), f32::from(viewport.height));
        let (width, height) = (width.max(320.), height.max(240.));

        let sidebar = gpui_component::v_flex()
            .id(sd::tables::test_ids::NAV)
            .w(px(sd::tables::SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            // The panel clips to a rectangle: its left corners are the sidebar's.
            .rounded_l(px(crate::native_dialog::PANEL_RADIUS - 1.))
            .border_r_1()
            .border_color(sidebar_border)
            .bg(sidebar_bg)
            .child(crate::controls::web_rem(div().w_full().child(self.search.clone())))
            .child(
                div()
                    .id("settings-dialog-nav-scroll")
                    .flex_1()
                    .min_h_0()
                    .rounded_bl(px(crate::native_dialog::PANEL_RADIUS - 1.))
                    .bg(sidebar_bg)
                    .overflow_y_scroll()
                    .track_scroll(&self.nav_scroll)
                    .child(crate::controls::web_rem(div().w_full().child(self.nav_view.clone()))),
            );

        let page = if searching {
            let tree = self.results_tree_now(&data, window, cx);
            if self.results_shown.as_ref() != Some(&tree) {
                self.results_shown = Some(tree.clone());
                if let Ok(tree) = serde_json::from_value(tree) {
                    self.results.update(cx, |view, cx| {
                        view.set_nested(tree, cx);
                    });
                }
            }
            // A page that showed nothing hides its band (no Embed lays it
            // out): look again each frame, data arriving may bring it back.
            let slots = self.result_slots.clone();
            div()
                .id(sd::tables::test_ids::RESULTS)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.results_scroll)
                .child(crate::controls::web_rem(div().w_full().child(self.results.clone())))
                .on_prepaint(move |bounds, window, cx| {
                    let width = (f32::from(bounds.size.width) - 64.).max(160.);
                    let hidden: Vec<Rc<ResultSlot>> = slots.slots.borrow().iter().filter(|slot| slot.shown.get() == Some(0)).cloned().collect();
                    for slot in hidden {
                        slots.measure(&slot, width, window, cx);
                    }
                })
                .into_any_element()
        } else {
            div().id(sd::tables::test_ids::PAGE).size_full().child(self.pane.clone()).into_any_element()
        };

        let close = Button::new(sd::tables::test_ids::CLOSE)
            .accessibility_label("Close")
            .ghost()
            .cursor_pointer()
            .small()
            .icon(gpui_component::Icon::new(crate::icons::registry::UI_CLOSE).small().text_color(muted))
            .on_click(|_, window, cx| Self::close(window, cx));

        let panel = crate::native_dialog::panel_frame(cx)
            .id(sd::tables::test_ids::DIALOG)
            .debug_selector(|| sd::tables::test_ids::DIALOG.into())
            // The genUI Dialog `content` recipe: `$color.dialog` (at
            // 85 % over a blur the IDE cannot draw: opaque here), the
            // `$color.border` hairline.
            .bg(theme::genui::color("dialog").alpha(1.))
            .border_color(sidebar_border)
            .relative()
            .w(px(width))
            .h(px(height))
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            // A press inside the panel never reaches the scrim's dismiss.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_action(|_: &CloseSettingsDialog, window, cx| Self::close(window, cx))
            .child(
                gpui_component::h_flex()
                    .size_full()
                    .child(sidebar)
                    .child(div().flex_1().min_w_0().h_full().child(page)),
            )
            .child(div().absolute().top(px(12.)).right(px(12.)).child(close));

        div()
            .id("settings-dialog-scrim")
            .absolute()
            .inset_0()
            .occlude()
            // The genUI Dialog `overlay` recipe: #00000099 (its backdrop blur
            // is the one thing gpui cannot draw).
            .bg(gpui::rgba(0x00000099))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, window, cx| Self::close(window, cx))
            .child(panel)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        let all: Value = serde_json::from_str(include_str!("../../../../../../packages/domain-contract/fixtures/settings-nav.json")).expect("settings-nav.json parses");
        all["dialog"].clone()
    }

    fn data(case: &Value) -> ViewerData {
        ViewerData {
            owner: case["role"] == "owner",
            this_device: case["device"].as_object().map(|d| (d["id"].as_str().unwrap().to_string(), d["name"].as_str().unwrap().to_string())),
            devices: case["devices"]
                .as_array()
                .map(|all| all.iter().map(|d| (d["id"].as_str().unwrap().to_string(), d["name"].as_str().unwrap().to_string(), "ui-device".to_string())).collect())
                .unwrap_or_default(),
            teams: case["teams"].as_array().map(|all| all.iter().filter_map(Value::as_str).map(|t| (t.to_string(), t.to_string())).collect()).unwrap_or_default(),
            team: None,
        }
    }

    /// THE nav ×4: every desktop `dialogCases` entry replays through the
    /// dialog's own model (the groups, their captions, their rows in order),
    /// and every row opens a section that lights it back.
    #[test]
    fn the_dialog_nav_replays_the_dialog_cases() {
        let fixture = fixture();
        let mut replayed = 0;
        for case in fixture["dialogCases"].as_array().unwrap() {
            if case["platform"] != PLATFORM {
                continue;
            }
            replayed += 1;
            let groups = nav_model(&data(case), None);
            let got: Vec<Value> = groups.iter().map(|g| json!({"id": g.id, "label": g.label, "items": g.rows.iter().map(|r| r.page.clone()).collect::<Vec<_>>()})).collect();
            assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
            for row in groups.iter().flat_map(|group| group.rows.iter()) {
                let section = section_for_page(&row.page).unwrap_or_else(|| panic!("{}: no section", row.page));
                assert_eq!(page_for_section(&section, None).as_deref(), Some(row.page.as_str()), "{}", row.page);
                assert!(!row.label.is_empty() && !row.icon.is_empty(), "{}", row.page);
                assert!(crate::exponential_ui_host::icon_path(&row.icon).is_some(), "{} icon {}", row.page, row.icon);
            }
            // The Team group carries the switcher, no other.
            assert!(groups.iter().all(|group| group.switcher == (group.id == "team")), "{}", case["name"]);
        }
        assert!(replayed > 0);
    }

    #[test]
    fn the_nav_paints_no_ground_of_its_own() {
        let theme = nav_theme().expect("the built-in theme");
        let grounds: Vec<&Value> = theme.recipes["Sidebar"]["sidebar"].iter().filter_map(|rule| rule.style.get("backgroundColor")).collect();
        assert!(!grounds.is_empty() && grounds.iter().all(|ground| **ground == json!("#00000000")), "{grounds:?}");
        assert_eq!(theme::genui::color("dialog").alpha(1.).a, 1.);
    }

    /// The lit row: a sub-page lights its page, the Assistant's agent page
    /// the Assistant row, a team agent none.
    #[test]
    fn a_sub_page_lights_its_page() {
        assert_eq!(page_for_section(&SettingsSection::Board("b".into()), None).as_deref(), Some("all-boards"));
        assert_eq!(page_for_section(&SettingsSection::McpActivity, None).as_deref(), Some("mcp"));
        assert_eq!(page_for_section(&SettingsSection::Prompt("p".into()), None).as_deref(), Some("prompts"));
        assert_eq!(page_for_section(&SettingsSection::Agent("a".into()), Some("a")).as_deref(), Some("assistant"));
        assert_eq!(page_for_section(&SettingsSection::Agent("b".into()), Some("a")), None);
        assert_eq!(head_page(&SettingsSection::Agent("b".into()), Some("a")).as_deref(), Some("agents"));
        assert_eq!(page_for_section(&SettingsSection::Device("d2".into()), None).as_deref(), Some("device:d2"));
        assert_eq!(first_team_section(true), SettingsSection::General);
        assert_eq!(first_team_section(false), SettingsSection::Members);
    }

    /// Every desktop link case opens a page this dialog has.
    #[test]
    fn every_link_case_opens_a_page_here() {
        let fixture = fixture();
        for case in fixture["linkCases"].as_array().unwrap() {
            if case["platform"] != PLATFORM {
                continue;
            }
            if let Some(page) = case["expected"]["page"].as_str() {
                assert!(section_for_page(page).is_some(), "{}: {page}", case["name"]);
            }
        }
    }

    /// The results pane replays `searchCases[].view` (desktop): the head,
    /// the bands (caption, action, node id, the page drawn in filter mode)
    /// in nav order, the empty title; and the documents raise no
    /// unexpected issue.
    #[test]
    fn the_results_replay_the_search_cases() {
        let fixture = fixture();
        let mut replayed = 0;
        for case in fixture["searchCases"].as_array().unwrap() {
            if case["platform"] != PLATFORM {
                continue;
            }
            replayed += 1;
            let query = case["query"].as_str().unwrap();
            let view = &case["view"];
            let (_, bands) = results_bands(query, &data(case)).expect("a search");
            let got: Vec<Value> = bands.iter().map(|b| json!({"page": b.page, "title": b.title, "action": b.action, "id": b.id, "render": "page"})).collect();
            assert_eq!(Value::Array(got), view["sections"], "{}", case["name"]);
            let tree = results_tree(query, &bands);
            let children = tree["children"].as_array().unwrap();
            assert_eq!(children[0]["children"][0]["props"]["text"], view["title"], "{}", case["name"]);
            match view["empty"].as_str() {
                Some(empty) => assert_eq!(children[1]["props"]["title"], empty, "{}", case["name"]),
                None => assert_eq!(children[0]["children"][1]["props"]["text"], view["caption"], "{}", case["name"]),
            }
            // Each band holds the page (an Embed the host draws), never rows.
            for band in &bands {
                let node = children.iter().find(|node| node["id"] == band.id.as_str()).expect("the band");
                assert_eq!(node["component"], "Section");
                assert_eq!(node["children"][0]["component"], "Embed");
            }
        }
        assert!(replayed > 0);
        let viewer = ViewerData { owner: true, teams: vec![("t1".into(), "Acme".into())], team: Some("t1".into()), ..Default::default() };
        let (_, digest) = results_bands("digest", &viewer).expect("a search");
        let trees = [
            ("settings-dialog-search", search_tree()),
            ("settings-dialog-nav", nav_tree(&nav_model(&viewer, Some("general")), &viewer.teams, Some("t1"))),
            ("settings-dialog-results", results_tree("digest", &digest)),
            ("settings-dialog-empty", results_tree("zzzz", &[])),
        ];
        for (id, tree) in trees {
            assert!(super::super::doc::duplicate_ids(&tree).is_empty(), "{id}");
            let bound = super::super::doc::bound_values(&tree);
            let mut surface = eui_core::surface::Surface::new(id, Default::default());
            let outcome = surface.set_nested(serde_json::from_value(tree).expect("parses"));
            let issues = super::super::doc::unexpected_issues(&bound, &outcome.issues);
            assert!(issues.is_empty(), "{id}: {issues:?}");
        }
    }

    /// The head counts what the pages really show: a page that shows
    /// nothing after all hides its band and leaves the count; none left =
    /// the empty state.
    #[test]
    fn the_head_counts_what_the_pages_show() {
        let band = |page: &str, index_rows, shown| ResultBand { page: page.into(), title: page.into(), action: "Open".into(), id: format!("settings-search-group-{page}"), index_rows, shown };
        let tree = results_tree("digest", &[band("notifications", 2, Some(1)), band("tools", 3, None), band("account", 1, Some(0))]);
        let children = tree["children"].as_array().unwrap();
        assert_eq!(children[0]["children"][1]["props"]["text"], "4 settings on 2 pages");
        let hidden = children.iter().find(|node| node["id"] == "settings-search-group-account").unwrap();
        assert_eq!(hidden["visible"], false);
        let tree = results_tree("digest", &[band("account", 1, Some(0))]);
        let children = tree["children"].as_array().unwrap();
        assert_eq!(children[0]["children"].as_array().unwrap().len(), 1);
        assert_eq!(children[1]["component"], "EmptyState");
    }
}
