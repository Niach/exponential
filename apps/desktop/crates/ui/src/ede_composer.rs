//! #EDE-361: THE New composer (new-composer.json) as eDE's shell draws it:
//! the page `new` of [`crate::ede_docs`]. The app's composer is a gpui view
//! ([`crate::chat_screen`] in [`crate::composer_dialog`]), not a genUI
//! document, so the holder builds the same composer from the catalogue
//! (Tabs `quiet`, the box with the title Input and the one text field, the
//! bottom row of subtle Selects, Menu for `···`) over the same rules and
//! writes: the tabs (`composer_tabs`), the team filter (`teamFilterPick`),
//! the issue's team > board pick (THE scope Select) and its property Selects
//! (`issue_draft`'s), an agent's read-only device and account and its model,
//! the `new:<userId>` draft with its state (composer-draft.json), Create =
//! `issues.create` and Send = ONE `sessions.send({agentId})`.
//!
//! The text is the shell's (`/draft/title`, `/draft/text`, typed in its
//! view): every edit reaches the holder as the page's input event; the
//! document carries `draft` with a `seeds.draft` seq the shell takes only
//! when it moves (a restore, a send, a discard), so an echo never writes
//! over what is being typed.
//!
//! Events: `open {tab?}` (the shell's entry: + = the default tab, New
//! issue = `issue`), `close` (the window went: the draft is written now),
//! `tab`, `teams`, `more`, `pick {slot}`, `text`, `ede-files {paths}`,
//! `unattach {key}`, `submit`, and the inputs `title` / `text`. A finished send asks the shell to `go` on: `close`, then
//! `chat:<root>` / `assistant` (the conversation it landed in) or
//! `issue:<identifier>` (the created issue).
//!
//! Files: the Composer's attach (the shell's chooser), a pasted or dropped
//! picture reach the holder as their paths (`ede-files`), read once and
//! staged as chips; Create uploads them as the issue's Files, a send into
//! the agent's team first. Not yet the shell's (the app's composer keeps
//! them): device tabs (a Temporary session's launcher), context chips.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use api::bus::DocEvent;
use domain::composer_draft::{self as draft_rules, ComposerDraftState, DraftAvailable, DraftIssue, DraftPicks};
use domain::new_composer::{
    composer_bottom_row, composer_has_content, composer_tabs, team_filter_shown, ComposerFieldMode, ComposerFormFactor, ComposerTab, ComposerTabKind, ComposerTabs, TeamFilter, NEW_COMPOSER,
};
use domain::IssuePriority;
use gpui::{App, AppContext as _, Context, Entity, Subscription};
use serde_json::{json, Value};
use sync::Store;

use crate::composer_context_row::{self as context_row, ContextSelect, ContextSlot};
use crate::new_composer::FilterTeam;

/// The page's key.
pub(crate) const PAGE: &str = "new";

/// The document's surface id.
const SURFACE_ID: &str = "ede-new-composer";

/// The bottom row's Selects' namespace.
const KEY: &str = "new-composer";

/// The issue's picks on its team (`issue_draft::IssueDraft`, headless).
#[derive(Clone, Debug)]
struct IssuePicks {
    team_id: String,
    status: crate::pickers::StatusPick,
    priority: IssuePriority,
    solo_member_id: Option<String>,
    has_agents: bool,
    assignee_id: Option<String>,
    assignee_agent_id: Option<String>,
    label_ids: Vec<String>,
}

impl IssuePicks {
    fn new(team_id: String, cx: &App) -> Self {
        let solo_member_id = crate::issue_draft::solo_member(&team_id, cx);
        Self {
            status: crate::issue_draft::default_status(&team_id, cx),
            priority: IssuePriority::None,
            has_agents: !crate::queries::team_agents(cx, &team_id).is_empty(),
            assignee_id: solo_member_id.clone(),
            assignee_agent_id: None,
            solo_member_id,
            label_ids: Vec::new(),
            team_id,
        }
    }

    /// `IssueDraft::apply_to_create`.
    fn apply_to_create(&self, input: &mut api::issues::IssuesCreateInput) {
        self.status.apply_to_create(input);
        input.priority = Some(self.priority);
        let assignee = api::issues::Assignee::of(self.assignee_id.as_deref(), self.assignee_agent_id.as_deref());
        input.assignee_id = assignee.user_id().map(str::to_string);
        input.assignee_agent_id = assignee.agent_id().map(str::to_string);
        if !self.label_ids.is_empty() {
            input.label_ids = Some(self.label_ids.clone());
        }
    }

    /// A restored issue half (`apply_issue_seed`).
    fn seed(&mut self, seed: &DraftIssue, cx: &App) {
        if let Some(status) = seed.status.as_deref() {
            let statuses = crate::queries::team_status_options(cx, &self.team_id);
            if let Some(found) = statuses.iter().find(|row| row.row_id.as_deref() == Some(status) || row.group_key == status) {
                self.status = crate::pickers::StatusPick::from_resolved(found);
            }
        }
        if let Some(priority) = seed.priority {
            self.priority = crate::chat_screen::new_host::priority_of(priority);
        }
        if seed.assignee_id.is_some() {
            self.assignee_id = seed.assignee_id.clone();
            self.assignee_agent_id = None;
        }
        if !seed.label_ids.is_empty() {
            self.label_ids = seed.label_ids.clone();
        }
    }

    /// status · priority · assignee · labels as `(slot, Select props)`
    /// (`IssueDraft::property_selects`).
    fn selects(&self, cx: &App) -> Vec<(&'static str, Value)> {
        let mut out = Vec::new();
        let statuses = crate::queries::team_status_options(cx, &self.team_id);
        let current = self.status.clone();
        let resolved = statuses
            .iter()
            .find(|status| status.row_id.is_some() && status.row_id == current.status_id || (current.status_id.is_none() && status.anchor() == current.anchor))
            .cloned()
            .unwrap_or_else(|| domain::statuses::constructed_default(current.anchor));
        let offered = self.offered_statuses(cx);
        out.push(("status", domain::issue_property_select::status_select_props(&crate::property_select::status_rows(&offered), Some(&resolved.group_key), false, None)));
        out.push(("priority", domain::issue_property_select::priority_select_props(self.priority.as_wire(), None)));
        if self.solo_member_id.is_none() || self.has_agents || self.assignee_agent_id.is_some() {
            let users = crate::queries::team_users(cx, &self.team_id);
            let agents = crate::queries::team_agents(cx, &self.team_id);
            out.push(("assignee", crate::issue_draft::assignee_props(&users, &agents, self.assignee_id.as_deref(), self.assignee_agent_id.as_deref())));
        }
        let labels = crate::queries::team_labels(cx, &self.team_id);
        out.push(("labels", crate::issue_draft::labels_props(&labels, &self.label_ids)));
        out
    }

    fn offered_statuses(&self, cx: &App) -> Vec<domain::statuses::ResolvedStatus> {
        let statuses = crate::queries::team_status_options(cx, &self.team_id);
        crate::pickers::status_menu_options(&statuses, crate::pickers::StatusMenuScope::Assignable).into_iter().cloned().collect()
    }

    /// A property Select's pick.
    fn pick(&mut self, slot: &str, value: &str, cx: &App) {
        match slot {
            "status" => {
                if let Some(status) = self.offered_statuses(cx).iter().find(|status| status.group_key == value) {
                    self.status = crate::pickers::StatusPick::from_resolved(status);
                }
            }
            "priority" => {
                let priority = IssuePriority::from_wire(value);
                if priority != IssuePriority::Unknown {
                    self.priority = priority;
                }
            }
            "assignee" => {
                let value = (value != crate::issue_draft::UNASSIGNED_OPTION).then_some(value);
                let assignee = crate::picker::assignee_picker::assignee_from_value(value);
                self.assignee_id = assignee.user_id().map(str::to_string);
                self.assignee_agent_id = assignee.agent_id().map(str::to_string);
            }
            "labels" => {
                let known: Vec<String> = crate::queries::team_labels(cx, &self.team_id).into_iter().map(|label| label.id).collect();
                self.label_ids = value.split(',').filter(|id| known.iter().any(|known| known == id)).map(str::to_string).collect();
            }
            _ => {}
        }
    }
}

/// How many pictures and other files one send carries (the app's composer).
const MAX_FILES: usize = 4;

/// A picked, pasted or dropped file, read when it came (the shell's paths
/// are the person's own files; a pasted picture's temporary file goes).
#[derive(Clone, Debug)]
struct Staged {
    key: u64,
    name: String,
    mime: String,
    bytes: std::sync::Arc<Vec<u8>>,
    /// Where the shell has it: a picture's tile shows it.
    path: String,
}

impl Staged {
    fn image(&self) -> bool {
        self.mime.starts_with("image/")
    }

    /// Its removable Chip (the app's file tile: the picture, else the file's glyph).
    fn chip(&self) -> Value {
        let lead = if self.image() {
            json!({"id": format!("nc_file_{}_lead", self.key), "component": "Image", "props": {"src": format!("file://{}", self.path), "alt": self.name, "fit": "cover", "width": 20, "height": 20, "loading": "eager", "fallback": "image"}, "style": {"borderRadius": 4}})
        } else {
            json!({"id": format!("nc_file_{}_lead", self.key), "component": "Icon", "props": {"name": "ui-attach", "size": "sm"}})
        };
        json!({
            "id": format!("nc_file_{}", self.key), "component": "Chip",
            "props": {"label": self.name, "shape": "rect", "removable": true},
            "slots": {"leading": lead},
            "on": {"remove": {"event": {"name": "unattach", "context": {"key": self.key}}}},
        })
    }
}

/// A file's type by its name (what the uploads declare).
fn mime_of(name: &str) -> &'static str {
    match name.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("pdf") => "application/pdf",
        Some("txt" | "md" | "log") => "text/plain",
        Some("json") => "application/json",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

/// The files the shell handed over, staged in order: regular files only,
/// pictures up to 10 MB, other files up to 50 MB, at most [`MAX_FILES`];
/// what does not fit is named in the error (the toast).
fn stage(paths: &[String], staged: &mut Vec<Staged>, next: &mut u64) -> Result<(), String> {
    let mut refused = Vec::new();
    for path in paths {
        let p = std::path::Path::new(path);
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
        let mime = mime_of(&name).to_string();
        let cap = if mime.starts_with("image/") { api::attachment_upload::MAX_IMAGE_UPLOAD_BYTES } else { api::attachment_upload::MAX_FILE_UPLOAD_BYTES };
        let fits = std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file() && (m.len() as usize) <= cap);
        let bytes = if fits && staged.len() < MAX_FILES { std::fs::read(p).ok() } else { None };
        match bytes {
            Some(bytes) => {
                *next += 1;
                staged.push(Staged { key: *next, name, mime, bytes: std::sync::Arc::new(bytes), path: path.clone() });
            }
            None => refused.push(name),
        }
    }
    if refused.is_empty() {
        Ok(())
    } else {
        Err(format!("Not attached: {}", refused.join(", ")))
    }
}

/// The composer, headless.
#[derive(Default)]
struct Composer {
    tab_pick: Option<String>,
    team_filter: TeamFilter,
    title: String,
    text: String,
    board: Option<String>,
    issue: Option<IssuePicks>,
    pending_issue_seed: Option<DraftIssue>,
    agent_models: HashMap<String, String>,
    draft: crate::composer_drafts::DraftField,
    restored: bool,
    /// A create or send in flight.
    busy: bool,
    /// Moves when the shell must take `draft` (a restore, a send, a discard).
    seed: u64,
    /// The viewer (the signed-in account's user; the demo's own).
    viewer: Option<String>,
    /// The files that go with the send (never kept in the draft).
    files: Vec<Staged>,
    next_file: u64,
}

impl Composer {
    fn me(&self, cx: &App) -> Option<String> {
        self.viewer.clone().or_else(|| crate::queries::active_account(cx).map(|account| account.user_id))
    }

    /// The viewer's agents across every member team (`tab_agents`).
    fn agents(&self, cx: &App) -> Vec<domain::rows::AgentDefRow> {
        crate::session_data::member_agent_defs_of(self.me(cx), cx)
    }

    fn tabs(&self, cx: &App) -> ComposerTabs {
        let agents = self.agents(cx);
        composer_tabs(&agents, self.me(cx).as_deref(), &[], self.tab_pick.as_deref(), ComposerFormFactor::Wide)
    }

    fn selected(&self, cx: &App) -> Option<ComposerTab> {
        self.tabs(cx).selected_tab().cloned()
    }

    fn selected_agent(&self, cx: &App) -> Option<domain::rows::AgentDefRow> {
        let tab = self.selected(cx).filter(|tab| tab.kind == ComposerTabKind::Agent)?;
        let id = tab.target_id()?;
        self.agents(cx).into_iter().find(|agent| agent.id == id)
    }

    fn filter_teams(cx: &App) -> Vec<FilterTeam> {
        let Some(store) = Store::try_global(cx) else { return Vec::new() };
        store.collections().teams_sorted(cx).into_iter().map(|team| FilterTeam { id: team.id, name: team.name }).collect()
    }

    fn team_in_filter(&self, team_id: &str, cx: &App) -> bool {
        let member = Store::try_global(cx).is_some_and(|store| store.collections().teams.read(cx).get(team_id).is_some());
        member
            && match &self.team_filter {
                TeamFilter::All => true,
                TeamFilter::Teams(ids) => ids.iter().any(|id| id == team_id),
            }
    }

    /// The Issue tab's board (`issue_board_id`): the pick, else the
    /// remembered issue scope, else the first board of the filtered teams.
    fn board_id(&mut self, cx: &mut App) -> Option<String> {
        let store = Store::try_global(cx)?;
        let collections = store.collections().clone();
        let usable = |this: &Self, id: &str, cx: &App| collections.boards.read(cx).get(id).is_some_and(|board| this.team_in_filter(&board.team_id, cx));
        if self.board.as_deref().is_some_and(|id| usable(self, id, cx)) {
            return self.board.clone();
        }
        let remembered = crate::scope_pill::resolve(crate::scope_pill::Surface::Issue, &crate::scope_pill::Open::default(), cx).board_id;
        let found = remembered.filter(|id| usable(self, id, cx)).or_else(|| {
            collections
                .teams_sorted(cx)
                .into_iter()
                .filter(|team| self.team_in_filter(&team.id, cx))
                .find_map(|team| collections.boards_in_team(&team.id, cx).into_iter().find(|board| board.team_id == team.id))
                .map(|board| board.id)
        });
        if found.is_some() || self.board.as_deref().is_some_and(str::is_empty) {
            self.board = found;
        }
        self.board.clone().filter(|id| usable(self, id, cx))
    }

    fn board_team(&self, cx: &App) -> Option<String> {
        let board = self.board.as_deref()?;
        Store::try_global(cx)?.collections().boards.read(cx).get(board).map(|board| board.team_id.clone())
    }

    /// The property picks on the board's team (`ensure_issue_draft`).
    fn ensure_issue(&mut self, cx: &mut App) {
        if self.board_id(cx).is_none() {
            return;
        }
        let Some(team) = self.board_team(cx) else { return };
        match &self.issue {
            Some(issue) if issue.team_id == team => {}
            Some(_) => {
                // #EXP-2125: another team's board: the team's picks go, the priority stays.
                let priority = self.issue.as_ref().map(|issue| issue.priority).unwrap_or(IssuePriority::None);
                let mut picks = IssuePicks::new(team, cx);
                picks.priority = priority;
                self.issue = Some(picks);
            }
            None => {
                let mut picks = IssuePicks::new(team, cx);
                if let Some(seed) = self.pending_issue_seed.take() {
                    picks.seed(&seed, cx);
                }
                self.issue = Some(picks);
            }
        }
    }

    /// composer-draft.json `state` (`draft_state`).
    fn draft_state(&self, cx: &App) -> ComposerDraftState {
        let has_issue = !self.title.is_empty() || self.board.is_some();
        let issue = self.issue.as_ref();
        ComposerDraftState {
            tab: self.tab_pick.clone(),
            teams: self.team_filter.clone(),
            issue: has_issue.then(|| DraftIssue {
                title: self.title.clone(),
                team_id: self.board_team(cx),
                board_id: self.board.clone(),
                status: issue.and_then(|issue| issue.status.status_id.clone()),
                priority: issue.and_then(|issue| crate::chat_screen::new_host::priority_number(issue.priority)),
                assignee_id: issue.and_then(|issue| issue.assignee_id.clone()),
                label_ids: issue.map(|issue| issue.label_ids.clone()).unwrap_or_default(),
            }),
            picks: DraftPicks {
                model: self.selected(cx).filter(|tab| tab.kind == ComposerTabKind::Agent).and_then(|tab| tab.target_id().and_then(|id| self.agent_models.get(id).cloned())),
                ..Default::default()
            },
            attachment_ids: Vec::new(),
            expanded: false,
        }
    }

    fn save_state(&mut self, cx: &mut App) {
        if !self.restored {
            return;
        }
        let state = self.draft_state(cx);
        let text = self.text.clone();
        self.draft.set_state(&text, state, cx);
    }

    fn has_content(&self) -> bool {
        composer_has_content(&self.text, Some(&self.title), &[]) || !self.files.is_empty()
    }

    /// The `new:` row back (`restore_draft`): its text, its state clamped
    /// to what the viewer has now. Waits for the shapes and the drafts.
    fn restore(&mut self, cx: &mut App) -> bool {
        if self.restored || !crate::navigation::shapes_ready(cx) || !crate::composer_drafts::ready(cx) {
            return false;
        }
        let Some(target) = crate::new_composer::draft_target(cx) else { return false };
        let team = Self::filter_teams(cx).first().map(|team| team.id.clone());
        self.draft = crate::composer_drafts::DraftField::new(Some(target), team);
        self.restored = true;
        let Some(key) = self.draft.key().map(str::to_string) else { return true };
        if self.text.is_empty() {
            self.text = crate::composer_drafts::shown(&key, cx);
        }
        let raw = crate::composer_drafts::local_state(&key, cx).map(|state| state.to_json()).or_else(|| crate::composer_drafts::synced_state(&key, cx));
        if let Some(raw) = raw {
            let tabs = self.tabs(cx);
            let available = DraftAvailable {
                tabs: tabs.visible.iter().chain(tabs.overflow.iter()).map(|tab| tab.value.clone()).collect(),
                team_ids: Self::filter_teams(cx).into_iter().map(|team| team.id).collect(),
                device_ids: Vec::new(),
                repository_ids: Vec::new(),
            };
            let state = draft_rules::restore_state(&raw, &available);
            if self.tab_pick.is_none() {
                self.tab_pick = state.tab.clone();
            }
            self.team_filter = state.teams.clone();
            if let Some(issue) = state.issue.clone() {
                if self.title.is_empty() {
                    self.title = issue.title.clone();
                }
                if self.board.is_none() {
                    self.board = issue.board_id.clone();
                }
                self.pending_issue_seed = Some(issue);
            }
            if let (Some(agent), Some(model)) = (state.tab.as_deref().and_then(|tab| tab.strip_prefix("agent:")), state.picks.model.clone()) {
                self.agent_models.insert(agent.to_string(), model);
            }
        }
        self.seed += 1;
        self.ensure_issue(cx);
        true
    }

    /// Drop the draft (a send, Create, Discard draft): text, title, state.
    fn discard(&mut self, cx: &mut App) {
        self.title.clear();
        self.text.clear();
        self.files.clear();
        self.issue = None;
        self.pending_issue_seed = None;
        self.draft.discard(cx);
        self.seed += 1;
    }
}

/// The page on the holder bus.
pub(crate) struct ComposerPage {
    state: Rc<RefCell<Composer>>,
    changed: crate::ede_docs::Changed,
    go: crate::ede_docs::Go,
    _watch: Option<Entity<Watch>>,
}

/// Rebuilds the page on every synced change (teams, boards, statuses, the
/// draft row arriving).
struct Watch {
    _subscriptions: Vec<Subscription>,
}

/// `ede_docs::open`'s arm for `new`.
pub(crate) fn open(key: &str, go: crate::ede_docs::Go, changed: crate::ede_docs::Changed, cx: &mut App) -> Option<Box<dyn crate::ede_docs::DocPage>> {
    if key != PAGE {
        return None;
    }
    let state: Rc<RefCell<Composer>> = Rc::default();
    let store = Store::try_global(cx).map(|store| (store.collections().clone(), store.state()));
    let watch = store.map(|(collections, sync_state)| {
        let state = state.clone();
        let changed = changed.clone();
        cx.new(move |cx: &mut Context<Watch>| {
            let on_change = move |_: &mut Watch, cx: &mut Context<Watch>| {
                {
                    let mut composer = state.borrow_mut();
                    composer.restore(cx);
                    composer.ensure_issue(cx);
                }
                changed(cx);
            };
            let mut subscriptions = collections.observe_all_with(cx, on_change.clone());
            subscriptions.push(cx.observe(&sync_state, move |this: &mut Watch, _, cx| on_change(this, cx)));
            Watch { _subscriptions: subscriptions }
        })
    });
    state.borrow_mut().restore(cx);
    Some(Box::new(ComposerPage { state, changed, go, _watch: watch }))
}

/// A Select node of the bottom row.
fn select_node(slot: &str, mut props: Value) -> Value {
    props["triggerVariant"] = json!("subtle");
    props["name"] = json!(format!("{KEY}-{slot}"));
    json!({"id": format!("nc_{slot}"), "component": "Select", "props": props, "on": {"change": {"event": {"name": "pick", "context": {"slot": slot}}}}})
}

impl ComposerPage {
    /// The document's tree for the composer now (the catalogue's parts).
    fn root(&self, composer: &mut Composer, cx: &mut App) -> Value {
        let copy = &NEW_COMPOSER.copy;
        let ids = &NEW_COMPOSER.test_ids;
        let tabs = composer.tabs(cx);
        let agents = composer.agents(cx);
        let tab = tabs.selected_tab().cloned();
        let kind = tab.as_ref().map_or(ComposerTabKind::Issue, |tab| tab.kind);
        let icon = |tab: &ComposerTab| crate::new_composer::tab_icon(tab, &agents, cx);
        let color = |tab: &ComposerTab| crate::new_composer::tab_icon_color(tab, &agents);
        let mut tabs_node = crate::new_composer::tabs_tree(&tabs, &icon, &color);
        tabs_node["on"] = json!({"change": {"event": {"name": "tab"}}});
        tabs_node["props"]["value"] = json!(tabs.selected);
        let mut top = vec![tabs_node];
        // `···`: the tabs that did not fit, then Discard draft.
        let can_discard = composer.has_content();
        let mut more: Vec<Value> = tabs.overflow.iter().map(|tab| json!({"label": tab.label, "value": tab.value, "icon": icon(tab)})).collect();
        if can_discard {
            more.push(json!({"label": copy.discard, "value": crate::new_composer::DISCARD, "icon": "ui-close"}));
        }
        if !more.is_empty() {
            top.push(json!({
                "id": ids.more, "component": "Menu", "props": {"items": more, "align": "start"},
                "children": [{"id": "nc_more_button", "component": "Button", "props": {"icon": "ui-more", "variant": "ghost", "size": "icon"}}],
                "on": {"select": {"event": {"name": "more"}}},
            }));
        }
        top.push(json!({"id": "nc_top_space", "component": "Box", "style": {"flexGrow": 1}}));
        let teams = Composer::filter_teams(cx);
        if team_filter_shown(kind, teams.len()) {
            let mut props = crate::new_composer::team_filter_props(&composer.team_filter, &teams);
            props["name"] = json!(ids.team_filter);
            top.push(json!({"id": "nc_teams", "component": "Select", "props": props, "on": {"change": {"event": {"name": "teams"}}}}));
        }
        // THE BOX: the title (the Issue tab), the one text field, the files.
        let issue_tab = kind == ComposerTabKind::Issue;
        let placeholder = match kind {
            ComposerTabKind::Issue => copy.description_placeholder.clone(),
            ComposerTabKind::Agent => copy.agent_placeholder.replace("{name}", tab.as_ref().map_or("", |tab| tab.label.as_str())),
            ComposerTabKind::Device => copy.device_placeholder.clone(),
        };
        // The title and the staged files sit in the Composer's card, above
        // the text; the Composer's own control is `+` files (its attach,
        // paste and drop) and the send.
        let mut above = Vec::new();
        if issue_tab {
            above.push(json!({
                "id": ids.title, "component": "Input",
                "props": {"label": copy.title_placeholder, "name": "title", "variant": "bare", "placeholder": copy.title_placeholder, "value": {"@path": "/draft/title"}},
                "style": {"fontSize": 16, "fontWeight": 600},
            }));
        }
        if !composer.files.is_empty() {
            let chips: Vec<Value> = composer.files.iter().map(Staged::chip).collect();
            above.push(json!({"id": "nc_files", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "flexWrap": "wrap", "gap": 8}, "children": chips}));
        }
        let mut field = json!({
            "id": ids.field, "component": "Composer",
            "props": {"placeholder": placeholder, "value": {"@path": "/draft/text"}, "attachments": true},
            "on": {
                "submit": {"event": {"name": "submit"}},
                "change": {"event": {"name": "text", "context": {"text": {"@path": "/draft/text"}}}},
                "attach": {"event": {"name": "attach"}},
            },
        });
        // The Issue tab's send is Create issue (its name; the catalogue's
        // Composer draws the one round send).
        if issue_tab {
            field["props"]["submitLabel"] = json!(copy.create_issue);
        }
        if !above.is_empty() {
            field["slots"] = json!({"above": {"id": "nc_above", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 8, "paddingLeft": 10, "paddingRight": 10}, "children": above}});
        }
        // THE BOTTOM ROW: the selected tab's Selects.
        let mut bottom = Vec::new();
        match kind {
            ComposerTabKind::Issue => {
                composer.ensure_issue(cx);
                let board = composer.board_id(cx);
                if let Some(board) = board.as_deref().and_then(|id| Store::try_global(cx).and_then(|store| store.collections().boards.read(cx).get(id).cloned())) {
                    let only = match &composer.team_filter {
                        TeamFilter::Teams(ids) if ids.len() == 1 => ids.first().cloned(),
                        _ => None,
                    };
                    let pill = crate::scope_pill::ScopePill {
                        id: KEY.into(),
                        surface: crate::scope_pill::Surface::Issue,
                        value: domain::scope_picker::ScopeValue { team_id: Some(board.team_id.clone()), board_id: Some(board.id.clone()), team_ids: None },
                        resolved: None,
                        only,
                        disabled: composer.busy,
                        flash: 0,
                        host: None,
                        subtle: true,
                        on_pick: Rc::new(|_, _, _| {}),
                    };
                    bottom.push(select_node("board", pill.select_props(cx)));
                }
                if let Some(issue) = composer.issue.as_ref() {
                    bottom.extend(issue.selects(cx).into_iter().map(|(slot, props)| select_node(slot, props)));
                }
            }
            ComposerTabKind::Agent => {
                if let Some(agent) = composer.selected_agent(cx) {
                    let row = composer_bottom_row(kind, agent.model.is_some());
                    let (device, device_icon, login) = context_row::agent_runner(&agent, cx);
                    let copy = &domain::composer_context_row::COMPOSER_CONTEXT_ROW.copy;
                    for field in &row.fields {
                        let select = match field.id.as_str() {
                            "device" => Some(ContextSelect::read(KEY, ContextSlot::Device, device.clone(), device_icon.clone(), copy.no_device.clone())),
                            "account" => {
                                let mark = agent.cli.as_deref().and_then(coding::CodingAgent::parse).map(|cli| context_row::agent_mark(cli).to_string());
                                Some(ContextSelect::read(KEY, ContextSlot::Account, login.clone(), mark, context_row::login_placeholder(agent.cli.as_deref())))
                            }
                            "model" => Some(agent_model(composer, &agent, field.mode, cx)),
                            _ => None,
                        };
                        if let Some(select) = select {
                            bottom.push(select_node(field.id.as_str(), select.props()));
                        }
                    }
                }
            }
            ComposerTabKind::Device => {}
        }
        json!({
            "id": ids.root, "component": "Box",
            "style": {"display": "flex", "flexDirection": "column", "gap": 8, "padding": 16, "width": "100%"},
            "children": [
                {"id": "nc_top", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": 4}, "children": top},
                field,
                {"id": ids.bottom_row, "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": 4, "paddingLeft": 4}, "children": bottom},
            ],
        })
    }
}

/// An agent tab's model (`agent_model_select`): the definition's pin
/// (read-only), else this composer's pick, else the conversation's, else
/// the CLI default; every model listed explicitly.
fn agent_model(composer: &Composer, agent: &domain::rows::AgentDefRow, mode: ComposerFieldMode, cx: &App) -> ContextSelect {
    use coding::CodingAgentExt as _;
    let cli = agent.cli.as_deref().and_then(coding::CodingAgent::parse).unwrap_or(coding::CodingAgent::Claude);
    let conversation = crate::session_data::my_conversation(&agent.id, cx).and_then(|row| row.model).filter(|model| !model.is_empty());
    let current = agent.model.clone().or_else(|| composer.agent_models.get(&agent.id).cloned()).or(conversation).unwrap_or_else(|| cli.default_model().to_string());
    let options = crate::chat_screen::new_host::model_options(crate::coding_selects::model_choices_for(cli), &current);
    if mode == ComposerFieldMode::Read {
        let label = options.iter().find(|option| option.value == current).map(|option| option.label.clone());
        return ContextSelect::read(KEY, ContextSlot::Model, label, None, crate::chat_screen::MENU_MODEL.to_string());
    }
    ContextSelect {
        key: KEY.into(),
        slot: ContextSlot::Model,
        accounts: None,
        options,
        value: Some(current),
        placeholder: crate::chat_screen::MENU_MODEL.to_string(),
        disabled: composer.busy,
        on_pick: Some(Rc::new(|_, _, _| {})),
    }
}

/// A pick's value: a Select's `{value}` payload (or its context's).
fn picked(payload: &Option<Value>, context: &Value) -> Option<String> {
    let value = payload.as_ref().and_then(|p| p.get("value")).or_else(|| context.get("value"))?;
    Some(match value {
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","),
        other => other.to_string(),
    })
}

impl crate::ede_docs::DocPage for ComposerPage {
    fn doc(&self, cx: &mut App) -> Value {
        if crate::queries::active_account(cx).is_none() {
            return Value::Null;
        }
        self.document(cx)
    }

    fn event(&self, event: DocEvent, cx: &mut App) -> Result<(), String> {
        self.take(event, cx)
    }
}

impl ComposerPage {
    /// The document now (`{surfaceId, root, data, seeds, hasContent, busy}`).
    fn document(&self, cx: &mut App) -> Value {
        let mut composer = self.state.borrow_mut();
        let root = self.root(&mut composer, cx);
        json!({
            "surfaceId": SURFACE_ID,
            "root": root,
            "data": {"draft": {"title": composer.title, "text": composer.text}},
            "seeds": {"draft": composer.seed},
            "hasContent": composer.has_content(),
            "busy": composer.busy,
        })
    }

    fn take(&self, event: DocEvent, cx: &mut App) -> Result<(), String> {
        match event {
            DocEvent::Input { name, value, .. } => {
                let text = value.as_str().unwrap_or_default().to_string();
                let mut composer = self.state.borrow_mut();
                match name.as_str() {
                    "title" => {
                        composer.title = text;
                        composer.save_state(cx);
                    }
                    name if name == "text" || name == NEW_COMPOSER.test_ids.field => {
                        composer.text = text.clone();
                        let state = composer.draft_state(cx);
                        if composer.restored {
                            composer.draft.set_state(&text, state, cx);
                            composer.draft.edited(&text, cx);
                        }
                    }
                    // A Select reports its pick as an input too: its action takes it.
                    _ => {}
                }
                Ok(())
            }
            DocEvent::Action { name, context, payload, .. } => self.act(&name, &context, &payload, cx),
        }
    }
}

impl ComposerPage {
    fn act(&self, name: &str, context: &Value, payload: &Option<Value>, cx: &mut App) -> Result<(), String> {
        match name {
            "open" => {
                let tab = payload.as_ref().and_then(|p| p["tab"].as_str()).or_else(|| context["tab"].as_str()).map(str::to_string);
                let mut composer = self.state.borrow_mut();
                composer.restore(cx);
                if let Some(tab) = tab {
                    composer.tab_pick = Some(tab);
                    composer.save_state(cx);
                }
                // The shell's fresh view takes the text as it is.
                composer.seed += 1;
                composer.ensure_issue(cx);
                Ok(())
            }
            "close" => {
                self.state.borrow().draft.leave(cx);
                Ok(())
            }
            "tab" => {
                let value = picked(payload, context).ok_or("no tab")?;
                let mut composer = self.state.borrow_mut();
                composer.tab_pick = Some(value);
                composer.ensure_issue(cx);
                composer.save_state(cx);
                Ok(())
            }
            "more" => {
                let value = picked(payload, context).ok_or("no pick")?;
                let mut composer = self.state.borrow_mut();
                if value == crate::new_composer::DISCARD {
                    composer.discard(cx);
                } else {
                    composer.tab_pick = Some(value);
                    composer.save_state(cx);
                }
                Ok(())
            }
            "teams" => {
                let raw = picked(payload, context).unwrap_or_default();
                let ids: Vec<String> = Composer::filter_teams(cx).into_iter().map(|team| team.id).collect();
                let mut composer = self.state.borrow_mut();
                let next = crate::new_composer::team_filter_change(&composer.team_filter, &raw, &ids);
                if next != composer.team_filter {
                    composer.team_filter = next;
                    composer.ensure_issue(cx);
                    composer.save_state(cx);
                }
                Ok(())
            }
            "pick" => {
                let slot = context["slot"].as_str().ok_or("no slot")?.to_string();
                let value = picked(payload, context).ok_or("no value")?;
                let mut composer = self.state.borrow_mut();
                match slot.as_str() {
                    "board" => {
                        let world = crate::scope_pill::world(None, cx);
                        let next = domain::scope_picker::scope_select_change(&world, domain::scope_picker::ScopeMode::TeamBoard, false, &value, None);
                        if let Some(board) = next.board_id {
                            composer.board = Some(board);
                            composer.ensure_issue(cx);
                        }
                    }
                    "model" => {
                        if let Some(agent) = composer.selected_agent(cx) {
                            if agent.model.is_none() && !value.is_empty() {
                                composer.agent_models.insert(agent.id, value);
                            }
                        }
                    }
                    slot => {
                        if let Some(issue) = composer.issue.as_mut() {
                            issue.pick(slot, &value, cx);
                        }
                    }
                }
                composer.save_state(cx);
                Ok(())
            }
            // The Composer's change: its text (the input event carries it too).
            "text" => {
                let text = context["text"].as_str().unwrap_or_default().to_string();
                let mut composer = self.state.borrow_mut();
                if composer.text != text {
                    composer.text = text.clone();
                    if composer.restored {
                        let state = composer.draft_state(cx);
                        composer.draft.set_state(&text, state, cx);
                        composer.draft.edited(&text, cx);
                    }
                }
                Ok(())
            }
            // The shell's files (its chooser, a paste, a drop): their paths.
            "ede-files" => {
                let paths: Vec<String> = payload.as_ref().and_then(|p| p["paths"].as_array()).map(|paths| paths.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
                let mut composer = self.state.borrow_mut();
                let Composer { files, next_file, .. } = &mut *composer;
                if let Err(why) = stage(&paths, files, next_file) {
                    drop(composer);
                    crate::action_error::failed_action("attach", "the file", Some(why), cx);
                }
                Ok(())
            }
            "unattach" => {
                let key = context["key"].as_u64().ok_or("no file")?;
                self.state.borrow_mut().files.retain(|file| file.key != key);
                Ok(())
            }
            // The shell opens its chooser itself; its picks come as `ede-files`.
            "attach" => Ok(()),
            "submit" => self.submit(cx),
            other => Err(format!("no composer action {other}")),
        }
    }

    /// Create (the Issue tab) or Send (an agent tab).
    fn submit(&self, cx: &mut App) -> Result<(), String> {
        let selected = {
            let composer = self.state.borrow();
            if composer.busy {
                return Ok(());
            }
            composer.selected(cx)
        };
        match selected.map(|tab| tab.kind) {
            Some(ComposerTabKind::Issue) | None => self.create_issue(cx),
            Some(ComposerTabKind::Agent) => self.send_to_agent(cx),
            Some(ComposerTabKind::Device) => Err("a device tab is the app's".into()),
        }
    }

    /// `create_issue`: the issue (title, the text as its description, the
    /// picks); the draft goes, the composer closes, the issue opens.
    fn create_issue(&self, cx: &mut App) -> Result<(), String> {
        let (input, board_team) = {
            let mut composer = self.state.borrow_mut();
            let title = composer.title.trim().to_string();
            let Some(board_id) = composer.board_id(cx).filter(|_| !title.is_empty()) else {
                return Err("a title and a board first".into());
            };
            let mut input = api::issues::IssuesCreateInput::new(board_id, title);
            composer.ensure_issue(cx);
            if let Some(issue) = &composer.issue {
                issue.apply_to_create(&mut input);
            }
            let description = composer.text.trim().to_string();
            if !description.is_empty() {
                input.description = Some(description);
            }
            composer.busy = true;
            (input, composer.board_team(cx))
        };
        let files = self.state.borrow().files.clone();
        let transport = crate::queries::attachment_transport(cx);
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            self.state.borrow_mut().busy = false;
            crate::action_error::failed_action("create", "the issue", Some("Not signed in.".into()), cx);
            return Ok(());
        };
        let (state, changed, go) = (self.state.clone(), self.changed.clone(), self.go.clone());
        let board_id = input.board_id.clone();
        cx.spawn(async move |cx| {
            // The issue, then its files as Files rows (the app's composer
            // uploads them after the create; a failed one is logged).
            let result = cx
                .background_executor()
                .spawn(async move {
                    let output = api::issues::issues_create(&trpc, &input)?;
                    if let Some(transport) = transport {
                        for file in &files {
                            if let Err(e) = transport.upload_as_file(&output.issue.id, &file.name, &file.mime, &file.bytes) {
                                log::warn!("[ede-composer] file upload failed: {e}");
                            }
                        }
                    }
                    Ok::<_, api::ApiError>(output)
                })
                .await;
            let _ = cx.update(|cx| {
                state.borrow_mut().busy = false;
                match result {
                    Ok(output) => {
                        if let Some(team) = board_team.as_deref() {
                            crate::scope_pill::record(crate::scope_pill::Surface::Issue, team, Some(&board_id), cx);
                        }
                        state.borrow_mut().discard(cx);
                        let identifier = output.issue.identifier.clone().unwrap_or_else(|| output.issue.id.clone());
                        go(format!("issue:{identifier}"), cx);
                    }
                    Err(err) => crate::action_error::failed_action_err("create", "the issue", &err, cx),
                }
                changed(cx);
            });
        })
        .detach();
        Ok(())
    }

    /// An agent tab's send: ONE `sessions.send({agentId})` into the
    /// viewer's conversation with it; the composer closes onto it.
    fn send_to_agent(&self, cx: &mut App) -> Result<(), String> {
        let (agent, text, model) = {
            let composer = self.state.borrow();
            let Some(agent) = composer.selected_agent(cx) else { return Err("no agent".into()) };
            let text = composer.text.trim().to_string();
            if text.is_empty() {
                return Err("nothing to send".into());
            }
            let model = agent.model.is_none().then(|| composer.agent_models.get(&agent.id).cloned()).flatten();
            (agent, text, model)
        };
        let team_id = agent.team_id.clone().or_else(|| Composer::filter_teams(cx).first().map(|team| team.id.clone())).ok_or("no team")?;
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            crate::action_error::failed_action("send", "the message", Some("Sign in and wait for sync before sending.".into()), cx);
            return Ok(());
        };
        let mut input = crate::chat_launch::agent_send_input(&team_id, &agent.id, &text, Vec::new());
        input.model = model;
        let files = self.state.borrow().files.clone();
        let transport = crate::queries::attachment_transport(cx);
        if !files.is_empty() && transport.is_none() {
            crate::action_error::failed_action("upload", "the attachment", None, cx);
            return Ok(());
        }
        self.state.borrow_mut().busy = true;
        let assistant = crate::teams_pick::is_my_assistant(&agent, cx);
        let (state, changed, go) = (self.state.clone(), self.changed.clone(), self.go.clone());
        cx.spawn(async move |cx| {
            // #EXP-1714: the files go up into the agent's team first, the
            // send names them (a failed upload is the toast, the files stay).
            let uploaded = cx
                .background_executor()
                .spawn(async move {
                    let mut ids = Vec::new();
                    if let Some(transport) = transport {
                        for file in &files {
                            ids.push(transport.upload_team_session_file(&team_id, &file.name, &file.mime, &file.bytes).map_err(|e| e.to_string())?.id);
                        }
                    }
                    Ok::<_, String>(ids)
                })
                .await;
            let ids = match uploaded {
                Ok(ids) => ids,
                Err(why) => {
                    let _ = cx.update(|cx| {
                        state.borrow_mut().busy = false;
                        crate::action_error::failed_action("upload", "the attachment", Some(why), cx);
                        changed(cx);
                    });
                    return;
                }
            };
            input.attachment_ids = Some(ids).filter(|ids| !ids.is_empty());
            let plan = cx.update(|cx| crate::sealing::plan_send(&input, cx));
            let result = cx.background_executor().spawn(async move { crate::sealing::send_blocking(&trpc, &input, &plan) }).await;
            let _ = cx.update(|cx| {
                state.borrow_mut().busy = false;
                match result {
                    Ok(output) => {
                        state.borrow_mut().discard(cx);
                        let page = if assistant { crate::ede_chat::ASSISTANT_PAGE.to_string() } else { format!("{}{}", crate::ede_chat::CHAT_PREFIX, output.session_id) };
                        go(page, cx);
                    }
                    Err(err) => crate::action_error::failed_action_err("send", "the message", &err, cx),
                }
                changed(cx);
            });
        })
        .detach();
        Ok(())
    }
}

/// #EDE-361: the demo page for eDE's goldens (`ede-shell/src/demo/
/// holder-docs.json`, `settings_bench::ede`): the composer on `tab` with a
/// title and a text, over a store the caller seeded, as `viewer` sees it.
#[cfg(test)]
pub(crate) fn demo_doc(viewer: &str, tab: &str, title: &str, text: &str, cx: &mut App) -> Value {
    let state = Rc::new(RefCell::new(Composer { viewer: Some(viewer.to_string()), tab_pick: Some(tab.to_string()), title: title.to_string(), text: text.to_string(), restored: true, ..Composer::default() }));
    let page = ComposerPage { state, changed: Rc::new(|_| {}), go: Rc::new(|_, _| {}), _watch: None };
    page.document(cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pick_reads_the_payload_then_the_context() {
        assert_eq!(picked(&Some(json!({"value": "b1"})), &json!({})), Some("b1".into()));
        assert_eq!(picked(&None, &json!({"value": "agent:a1"})), Some("agent:a1".into()));
        assert_eq!(picked(&Some(json!({"value": ["t1", "t2"]})), &json!({})), Some("t1,t2".into()));
        assert_eq!(picked(&None, &json!({})), None);
    }

    #[test]
    fn files_stage_within_their_caps() {
        let dir = std::env::temp_dir().join(format!("ede-composer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shot = dir.join("shot.png");
        std::fs::write(&shot, b"png").unwrap();
        let (mut staged, mut next) = (Vec::new(), 0);
        let paths = vec![shot.to_string_lossy().to_string(), dir.to_string_lossy().to_string(), dir.join("gone.txt").to_string_lossy().to_string()];
        let refused = stage(&paths, &mut staged, &mut next).unwrap_err();
        assert_eq!(staged.len(), 1, "a directory and a missing file are not files");
        assert_eq!((staged[0].name.as_str(), staged[0].mime.as_str(), staged[0].bytes.as_slice()), ("shot.png", "image/png", &b"png"[..]));
        assert!(refused.contains("gone.txt"));
        let many: Vec<String> = (0..5).map(|_| shot.to_string_lossy().to_string()).collect();
        assert!(stage(&many, &mut staged, &mut next).is_err());
        assert_eq!(staged.len(), MAX_FILES);
        assert_eq!(staged[0].chip()["slots"]["leading"]["component"], "Image");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bottom_select_is_subtle_and_named() {
        let node = select_node("status", json!({"options": []}));
        assert_eq!(node["props"]["triggerVariant"], "subtle");
        assert_eq!(node["props"]["name"], "new-composer-status");
        assert_eq!(node["on"]["change"]["event"]["context"]["slot"], "status");
    }
}
