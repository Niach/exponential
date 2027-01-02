//! #EXP-2696 (`new-composer.json`): THE New composer's half of
//! [`ChatScreenView`]: the tabs and what a pick moves (the agent row's pick,
//! the device), the team filter, the Issue tab (its title, its team > board
//! and property picks, Create), the bottom row per tab, and the `new:` draft
//! with its STATE (written with the text, restored on reopen, kept on close,
//! dropped on a send / Create / Discard).

use domain::composer_draft::{self as draft_rules, ComposerDraftState, DraftAvailable, DraftIssue, DraftPicks};
use domain::new_composer::{
    composer_bottom_row, composer_row, composer_tabs, device_tab, ComposerFieldMode, ComposerFormFactor, ComposerTab, ComposerTabKind,
    ComposerTabs, ComposerTabsDevice, ComposerTabsInput, ComposerTargetState, TeamFilter, NEW_COMPOSER,
};

use super::*;
use crate::composer_context_row::{ContextOption, ContextSelect, ContextSlot};

/// A priority as the draft state's number (Linear's order: none 0 … low 4).
pub(crate) fn priority_number(priority: domain::IssuePriority) -> Option<i64> {
    match priority {
        domain::IssuePriority::None => Some(0),
        domain::IssuePriority::Urgent => Some(1),
        domain::IssuePriority::High => Some(2),
        domain::IssuePriority::Medium => Some(3),
        domain::IssuePriority::Low => Some(4),
        domain::IssuePriority::Unknown => None,
    }
}

pub(crate) fn priority_of(number: i64) -> domain::IssuePriority {
    match number {
        1 => domain::IssuePriority::Urgent,
        2 => domain::IssuePriority::High,
        3 => domain::IssuePriority::Medium,
        4 => domain::IssuePriority::Low,
        _ => domain::IssuePriority::None,
    }
}

/// A model list as Select options; a current model outside it (a pinned
/// id) still reads as itself.
pub(crate) fn model_options(choices: &[(&str, &str)], current: &str) -> Vec<ContextOption> {
    let mut options: Vec<ContextOption> =
        choices.iter().map(|(label, value)| ContextOption { value: (*value).to_string(), label: (*label).to_string(), ..Default::default() }).collect();
    if !current.is_empty() && !options.iter().any(|option| option.value == current) {
        options.push(ContextOption { value: current.to_string(), label: current.to_string(), ..Default::default() });
    }
    options
}

/// The model + effort Select's value (`model|effort`, the CLI default
/// effort = empty), iOS `modelEffortSelect`.
fn model_effort_value(model: &str, effort: &str) -> String {
    format!("{model}|{effort}")
}

/// The model + effort Select's rows: per model, its CLI default effort
/// (the model's label alone, `Opus`) then every level (`Opus · High`). A
/// current model outside the list (a pinned id) still gets its rows.
fn model_effort_options(models: &[(&str, &str)], efforts: &[(&str, &str)], current: &str) -> Vec<ContextOption> {
    let defaults = [("", "")];
    let efforts: Vec<(&str, &str)> = defaults.iter().copied().chain(efforts.iter().copied().filter(|(_, value)| !value.is_empty())).collect();
    model_options(models, current)
        .into_iter()
        .flat_map(|model| {
            efforts.iter().map(move |(label, value)| ContextOption {
                value: model_effort_value(&model.value, value),
                label: if value.is_empty() { model.label.clone() } else { format!("{} · {label}", model.label) },
                ..Default::default()
            })
        })
        .collect()
}

/// An issue description from the composer's text: the `[Image #N]`
/// markers go (the files ride as the issue's Files).
fn strip_image_markers(text: &str) -> String {
    text.lines()
        .map(|line| domain::plain_text::without_image_markers(line).map_or_else(|| line.to_string(), |out| out.trim_end().to_string()))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

impl ChatScreenView {
    // ── tabs ──────────────────────────────────────────────────────────────

    /// The viewer's agents across every member team (#EXP-2159; the
    /// composer has no active team, `new-composer.json` team filter).
    pub(super) fn tab_agents(&self, cx: &App) -> Vec<domain::rows::AgentDefRow> {
        crate::session_data::member_agent_defs(cx)
    }

    /// Every listed device as the tabs read it: the launch candidates are the
    /// targets, the other synced ones only say why they cannot be sent to.
    fn tab_devices(&self, cx: &App) -> Vec<ComposerTabsDevice> {
        let mut devices: Vec<ComposerTabsDevice> = self
            .device
            .devices
            .iter()
            .map(|device| ComposerTabsDevice {
                id: device.device_id.clone(),
                // The machine's own name: the picker line's " — This device"
                // / " — <owner>" stays in the device Select.
                name: device.label.split(" — ").next().unwrap_or_default().to_string(),
                online: true,
                coding: true,
            })
            .collect();
        let Some(store) = Store::try_global(cx) else { return devices };
        let now = chrono::Utc::now().timestamp_millis();
        for row in store.collections().devices.read(cx).iter() {
            let Some(id) = row.device_id.as_deref().filter(|id| !devices.iter().any(|device| device.id == *id)) else { continue };
            let (online, coding) = (crate::device_settings::device_is_online(row, now), !row.agent_ids().is_empty());
            // Startable by its row but no candidate (another team's, remote
            // start is off): not a target, and nothing to say about it.
            if online && coding {
                continue;
            }
            let name = row.label.as_deref().map(str::trim).filter(|label| !label.is_empty()).unwrap_or(id).to_string();
            devices.push(ComposerTabsDevice { id: id.to_string(), name, online, coding });
        }
        devices
    }

    fn tab_agents_loaded(&self, cx: &App) -> bool {
        Store::try_global(cx).is_some_and(|store| {
            let collections = store.collections();
            collections.teams.read(cx).is_caught_up() && collections.agents.read(cx).is_caught_up()
        })
    }

    fn tab_devices_loaded(&self, cx: &App) -> bool {
        self.launch.is_some() && self.team_id.is_some() && Store::try_global(cx).is_some_and(|store| store.collections().devices.read(cx).is_caught_up())
    }

    /// The seeked device can settle: the list is in and has one; without a
    /// device the default takes it, which needs the agents.
    fn sought(&self, cx: &App) -> bool {
        self.tab_devices_loaded(cx) && (self.device.device_id.is_some() || self.tab_agents_loaded(cx))
    }

    /// The top row for the viewer now.
    pub(super) fn new_tabs(&self, cx: &App) -> ComposerTabs {
        let agents = self.tab_agents(cx);
        let me = queries::active_account(cx).map(|account| account.user_id);
        let devices = self.tab_devices(cx);
        let devices_loaded = self.tab_devices_loaded(cx);
        // A launch that named no device: the settled one, held until the
        // device list is in (never the default agent meanwhile).
        let seeking = self.seeking_device && self.tab_pick.is_none();
        let sought = self.device.device_id.as_deref().filter(|_| seeking).map(device_tab);
        let mut tabs = composer_tabs(
            &agents,
            ComposerTabsInput {
                me: me.as_deref(),
                devices: &devices,
                picked: self.tab_pick.as_deref().or(sought.as_deref()),
                picked_name: self.tab_name.as_deref(),
                agents_loaded: self.tab_agents_loaded(cx),
                devices_loaded,
            },
        );
        if seeking && !self.sought(cx) {
            tabs.state = ComposerTargetState::Loading;
            tabs.notice = None;
        }
        tabs
    }

    /// The agent the send goes to: the selected tab's own, never another in
    /// its place (`None` also while a launch subject just took the row).
    pub(super) fn tab_agent(&self, cx: &App) -> Option<domain::rows::AgentDefRow> {
        if self.agent_pick.as_deref() == Some("temporary") {
            return None;
        }
        let tab = self.selected_tab(cx).filter(|tab| tab.kind == ComposerTabKind::Agent)?;
        self.tab_agents(cx).into_iter().find(|agent| Some(agent.id.as_str()) == tab.target_id())
    }

    /// #EXP-2974: the start may go out: the selected target is there and it
    /// is the one the send would use.
    pub(super) fn target_ready(&self, cx: &App) -> bool {
        let tabs = self.new_tabs(cx);
        let Some(tab) = tabs.selected_tab().filter(|_| tabs.state == ComposerTargetState::Ready) else { return false };
        match tab.kind {
            ComposerTabKind::Issue => false,
            ComposerTabKind::Agent => self.agent_pick.as_deref() == tab.target_id() && self.tab_agent(cx).is_some(),
            ComposerTabKind::Device => self.agent_pick.as_deref() == Some("temporary") && self.device.device_id.as_deref() == tab.target_id(),
        }
    }

    /// The selected tab (the default when nothing was picked).
    pub(super) fn selected_tab(&self, cx: &App) -> Option<ComposerTab> {
        self.new_tabs(cx).selected_tab().cloned()
    }

    /// The Issue tab shows (Create, the title, the property picks).
    pub(super) fn on_issue_tab(&self, cx: &App) -> bool {
        self.selected_tab(cx).is_some_and(|tab| tab.kind == ComposerTabKind::Issue)
    }

    /// A tab press (the row or `···`): the pick moves the agent row's pick
    /// (an agent = its chat, Issue and a device = a Temporary session on the
    /// device) and the state is written.
    pub(super) fn pick_tab(&mut self, value: String, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.tab_pick = Some(value);
        self.tab_name = None;
        self.seeking_device = false;
        self.settle_tab(window, cx);
        self.save_state(cx);
        cx.notify();
    }

    /// Bring the agent row's pick and the device in line with the selected
    /// tab (every render). #EXP-2974: a pick stays when its target is gone.
    pub(super) fn settle_tab(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let tabs = self.new_tabs(cx);
        if self.tab_pick.is_none() {
            if self.seeking_device {
                // The sought device is the pick the moment the list is in; a
                // later one changes nothing.
                if self.sought(cx) {
                    self.seeking_device = false;
                    self.tab_pick = Some(tabs.selected.clone());
                }
            } else if self.restored && self.has_content(cx) && self.tab_agents_loaded(cx) {
                // Once there is something to lose, the shown default IS the
                // pick: an agent list that changes never moves it.
                self.tab_pick = Some(tabs.selected.clone());
                self.save_state(cx);
            }
        }
        let Some(tab) = tabs.selected_tab().cloned() else { return };
        let ready = tabs.state == ComposerTargetState::Ready;
        // The pick's name, kept for when its target is gone.
        if ready && self.tab_pick.is_some() && self.tab_name.as_deref() != Some(tab.label.as_str()) {
            self.tab_name = Some(tab.label.clone());
        }
        let pick = match tab.kind {
            ComposerTabKind::Agent => tab.target_id().map(str::to_string),
            ComposerTabKind::Issue | ComposerTabKind::Device => Some("temporary".to_string()),
        };
        if pick.is_some() && pick != self.agent_pick {
            if let Some(pick) = pick {
                self.pick_agent(pick, cx);
            }
        }
        if ready && tab.kind == ComposerTabKind::Device {
            if let Some(id) = tab.target_id().filter(|id| self.device.device_id.as_deref() != Some(*id)) {
                self.set_device(id.to_string(), window, cx);
            }
        }
        if tab.kind == ComposerTabKind::Issue {
            self.ensure_issue_draft(window, cx);
        }
    }

    /// #EXP-2696 (DEV-ONLY, `EXP_DEV_NEW_COMPOSER_TAB`): Home starts on the
    /// capture's tab once it is in the row: `agent` = the first team agent
    /// whose definition pins a model (else the first team agent), `device`
    /// = the first online coding device other than this IDE.
    pub(super) fn dev_tab(&mut self, cx: &App) {
        // #EXP-2841: `EXP_DEV_DIALOG=new` hands the hook to the dialog.
        if self.in_dialog() != crate::screens::dev_new_composer_dialog() {
            return;
        }
        let tabs = self.new_tabs(cx);
        let agents = self.tab_agents(cx);
        let all: Vec<&ComposerTab> = tabs.tabs.iter().collect();
        // Presence is only known once the devices caught up (before, an
        // offline machine still reads as online).
        let devices_known = Store::global(cx).collections().devices.read(cx).is_caught_up();
        let agent_of = |tab: &ComposerTab| tab.target_id().and_then(|id| agents.iter().find(|agent| agent.id == id));
        let picked = crate::screens::take_dev_new_composer_tab(|kind| {
            let tab = match kind {
                "issue" => all.iter().find(|tab| tab.kind == ComposerTabKind::Issue),
                "assistant" => all.iter().find(|tab| agent_of(tab).is_some_and(|agent| agent.is_assistant())),
                "agent" => {
                    let team = |tab: &&&ComposerTab| tab.kind == ComposerTabKind::Agent && agent_of(tab).is_some_and(|agent| !agent.is_assistant());
                    all.iter().filter(team).find(|tab| agent_of(tab).is_some_and(|agent| agent.model.is_some())).or_else(|| all.iter().find(team))
                }
                // ANOTHER machine (the capture's stub), waited for: this
                // IDE's own entry is there first and can drop out again.
                "device" if devices_known => {
                    let own = |tab: &&&ComposerTab| self.device.devices.iter().any(|device| device.is_own && Some(device.device_id.as_str()) == tab.target_id());
                    all.iter().filter(|tab| tab.kind == ComposerTabKind::Device).find(|tab| !own(tab))
                }
                // #EXP-2772 (`new-composer-design`): the same, never a phone
                // (its `local` agent picks no design system).
                "coding-device" if devices_known => {
                    let own = |tab: &&&ComposerTab| self.device.devices.iter().any(|device| device.is_own && Some(device.device_id.as_str()) == tab.target_id());
                    let rows = Store::global(cx).collections().devices.read(cx);
                    let phone = |tab: &&&ComposerTab| {
                        tab.target_id().is_some_and(|id| rows.iter().any(|row| row.device_id.as_deref() == Some(id) && row.is_phone()))
                    };
                    all.iter().filter(|tab| tab.kind == ComposerTabKind::Device).find(|tab| !own(tab) && !phone(tab))
                }
                _ => None,
            };
            tab.map(|tab| tab.value.clone())
        });
        if picked.is_some() {
            self.tab_pick = picked;
            self.tab_name = None;
            self.seeking_device = false;
        }
    }

    /// The field's hint for the selected tab (a subject keeps its own).
    pub(super) fn tab_placeholder(&self, cx: &App) -> SharedString {
        if !matches!(self.subject, Subject::None) {
            return placeholder_for_subject(&self.subject);
        }
        domain::new_composer::composer_placeholder(self.selected_tab(cx).as_ref()).into()
    }

    // ── the team filter ───────────────────────────────────────────────────

    /// The viewer's teams, in name order.
    pub(super) fn filter_teams(&self, cx: &App) -> Vec<crate::new_composer::FilterTeam> {
        let Some(store) = Store::try_global(cx) else { return Vec::new() };
        store
            .collections()
            .teams_sorted(cx)
            .into_iter()
            .map(|team| crate::new_composer::FilterTeam { id: team.id, name: team.name })
            .collect()
    }

    /// A filter pick: it scopes a plain chat's team and the Issue tab's team
    /// options (#EXP-2782: never the Assistant's; it has no team scope).
    pub(super) fn set_team_filter(&mut self, filter: TeamFilter, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if let TeamFilter::Teams(ids) = &filter {
            if let Some(first) = ids.first().filter(|first| self.team_id.as_deref() != Some(first.as_str()) && !self.to_assistant(cx)) {
                let pick = self.agent_pick.clone();
                self.team_override = Some(first.clone());
                self.scope_carry = true;
                self.sync_team(window, cx);
                self.agent_pick = pick;
            }
            // The Issue tab's board must sit in a filtered team.
            let board_team = self.issue_board.as_deref().and_then(|board| Store::global(cx).collections().boards.read(cx).get(board).map(|b| b.team_id.clone()));
            if board_team.is_some_and(|team| !ids.contains(&team)) {
                self.issue_board = None;
            }
        }
        self.team_filter = filter;
        self.save_state(cx);
        cx.notify();
    }

    /// With every team in the filter and nothing naming one, the chat goes
    /// to the first team (there is no team pill to wait on any more).
    pub(super) fn settle_filter_team(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if !self.scope_open() || self.team_filter != TeamFilter::All {
            return;
        }
        let Some(first) = self.filter_teams(cx).into_iter().next() else { return };
        let pick = self.agent_pick.clone();
        self.team_override = Some(first.id);
        self.sync_team(window, cx);
        self.agent_pick = pick;
    }

    // ── the Issue tab ─────────────────────────────────────────────────────

    /// The Issue tab's board, never empty while the filtered teams have one
    /// (web `use-new-composer` `boardId`): the pick, else the screen's
    /// board, else the remembered issue scope (scope-picker.json), else the
    /// first board of the filtered teams. So the property Selects show
    /// from the start (new-composer.json `bottomRow.issue`).
    pub(super) fn issue_board_id(&mut self, cx: &mut gpui::Context<Self>) -> Option<String> {
        let usable = |this: &Self, id: &str, cx: &App| {
            Store::global(cx).collections().boards.read(cx).get(id).is_some_and(|board| this.issue_team_in_filter(&board.team_id, cx))
        };
        if self.issue_board.as_deref().is_some_and(|id| usable(self, id, cx)) {
            return self.issue_board.clone();
        }
        let screen = navigation::new_issue_board(&self.nav, cx).filter(|id| !id.is_empty());
        let remembered = crate::scope_pill::resolve(crate::scope_pill::Surface::Issue, &crate::scope_pill::Open::default(), cx).board_id;
        let found = [screen, remembered].into_iter().flatten().find(|id| usable(self, id, cx)).or_else(|| {
            let collections = Store::global(cx).collections().clone();
            collections
                .teams_sorted(cx)
                .into_iter()
                .filter(|team| self.issue_team_in_filter(&team.id, cx))
                .find_map(|team| collections.boards_in_team(&team.id, cx).into_iter().find(|board| board.team_id == team.id))
                .map(|board| board.id)
        });
        // A restored pick whose board has not synced yet stays put.
        if found.is_some() || self.issue_board.as_deref().is_some_and(str::is_empty) {
            self.issue_board = found;
        }
        self.issue_board.clone().filter(|id| usable(self, id, cx))
    }

    /// A team the Issue tab may file into: a member team in the filter.
    fn issue_team_in_filter(&self, team_id: &str, cx: &App) -> bool {
        let member = Store::global(cx).collections().teams.read(cx).get(team_id).is_some();
        member
            && match &self.team_filter {
                TeamFilter::All => true,
                TeamFilter::Teams(ids) => ids.iter().any(|id| id == team_id),
            }
    }

    /// The Issue tab's team (its board's).
    pub(super) fn issue_team(&self, cx: &App) -> Option<String> {
        let board = self.issue_board.as_deref()?;
        Store::global(cx).collections().boards.read(cx).get(board).map(|board| board.team_id.clone())
    }

    /// The property picks' entity, on the board's team.
    pub(super) fn ensure_issue_draft(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.issue_board_id(cx).is_none() {
            return;
        }
        let Some(team) = self.issue_team(cx) else { return };
        match &self.issue_props {
            Some(props) if props.read(cx).team_id == team => {}
            Some(props) => props.update(cx, |props, cx| props.move_team(team, cx)),
            None => {
                let props = cx.new(|cx| crate::issue_draft::IssueDraft::new(team, window, cx));
                self._subscriptions.push(cx.observe(&props, |this: &mut Self, _, cx| {
                    this.save_state(cx);
                    cx.notify();
                }));
                self.issue_props = Some(props);
                if let Some(seed) = self.pending_issue_seed.take() {
                    self.apply_issue_seed(seed, cx);
                }
            }
        }
    }

    /// A restored (or seeded) issue half lands on the picks.
    fn apply_issue_seed(&mut self, seed: DraftIssue, cx: &mut gpui::Context<Self>) {
        let Some(props) = self.issue_props.clone() else {
            self.pending_issue_seed = Some(seed);
            return;
        };
        props.update(cx, |props, cx| {
            if let Some(status) = seed.status.as_deref() {
                let statuses = queries::team_status_options(cx, &props.team_id);
                if let Some(found) = statuses.iter().find(|row| row.row_id.as_deref() == Some(status) || row.group_key == status) {
                    props.status = crate::pickers::StatusPick::from_resolved(found);
                }
            }
            if let Some(priority) = seed.priority {
                props.priority = priority_of(priority);
            }
            if seed.assignee_id.is_some() {
                props.assignee_id = seed.assignee_id.clone();
                props.assignee_agent_id = None;
            }
            if !seed.label_ids.is_empty() {
                props.selected_label_ids = seed.label_ids.clone();
            }
            cx.notify();
        });
    }

    /// The board pick (THE scope pill, team > board, subtle).
    pub(super) fn pick_issue_board(&mut self, board_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.issue_board = Some(board_id);
        self.ensure_issue_draft(window, cx);
        self.save_state(cx);
        cx.notify();
    }

    /// Create: the issue (title, the text as its description, the picks),
    /// then the draft goes and the composer closes (a floating one) or
    /// empties (Home's).
    pub(super) fn create_issue(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.creating {
            return;
        }
        let title = self.title.read(cx).value().trim().to_string();
        let Some(board_id) = self.issue_board_id(cx).filter(|_| !title.is_empty()) else {
            let title = self.title.read(cx).focus_handle(cx);
            window.focus(&title, cx);
            return;
        };
        let mut input = api::issues::IssuesCreateInput::new(board_id.clone(), title);
        if let Some(props) = &self.issue_props {
            props.read(cx).apply_to_create(&mut input);
        }
        // The files ride as the issue's Files: their markers leave the text.
        let description = strip_image_markers(&self.input.read(cx).value());
        if !description.is_empty() {
            input.description = Some(description.clone());
        }
        if let Some(toast) = self.failed_toast.take() {
            toast.dismiss(cx);
        }
        let sent = self.sent_issue(Some(input.clone()), cx);
        // Every file goes up first, into the board's team, and the create
        // claims them by id: one that fails leaves nothing created.
        if self.uploading_early {
            let team_id = self.issue_team(cx).unwrap_or_default();
            let mut jobs = self.images.jobs();
            for job in &mut jobs {
                job.uploaded_id = job.uploaded_id.take().filter(|id| self.upload_teams.get(id) == Some(&team_id));
            }
            *self.create_after_upload.borrow_mut() = Some(crate::sent_issue::AfterUpload { sent, team_id, jobs });
            cx.notify();
            return;
        }
        if let Some(team) = self.issue_team(cx) {
            let teams = self.upload_teams.clone();
            self.images.forget_uploads(|id| teams.get(id) == Some(&team));
            if self.images.items().iter().any(|item| item.uploaded_id.is_none()) {
                self.upload_then_create(team, sent, window, cx);
                return;
            }
        }
        input.attachment_ids = Some(self.images.uploaded_ids()).filter(|ids| !ids.is_empty());
        self.creating = true;
        cx.notify();
        let view = cx.entity().downgrade();
        crate::issue_draft::spawn_create(
            input,
            None,
            window,
            cx,
            move |result, window, cx| {
                let Some(view) = view.upgrade() else {
                    match result {
                        Ok(_) => sent.created(&[], cx),
                        Err(failed) => sent.not_created(crate::action_error::failed_toast("create", "the issue", Some(failed.message.to_string())), cx),
                    }
                    return;
                };
                view.update(cx, |this, cx| {
                    this.creating = false;
                    match result {
                        Ok(issue_id) => {
                            this.discard(window, cx);
                            if this.in_dialog() {
                                this.sent_away = true;
                                clear_open_dialog(cx.entity().entity_id(), cx);
                                crate::native_dialog::close_then(window, cx, move |window, cx| {
                                    window.dispatch_action(Box::new(crate::actions::OpenIssue { issue_id }), cx);
                                });
                            } else {
                                window.dispatch_action(Box::new(crate::actions::OpenIssue { issue_id }), cx);
                            }
                        }
                        Err(failed) => {
                            crate::toast::show(crate::action_error::failed_toast("create", "the issue", Some(failed.message.to_string())), window, cx);
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    fn sent_issue(&self, input: Option<api::issues::IssuesCreateInput>, cx: &App) -> crate::sent_issue::SentIssue {
        crate::sent_issue::SentIssue {
            input,
            key: self.draft.key().unwrap_or_default().to_string(),
            team_id: self.draft.team_id().unwrap_or_default().to_string(),
            text: self.input.read(cx).value().to_string(),
            state: self.draft_state(cx),
        }
    }

    /// The composer goes away as a draft while its files go up: they end in
    /// the draft, and one that fails is named.
    pub(super) fn leave_uploading(&mut self, cx: &mut App) {
        if !self.uploading_early || !self.restored || self.draft.key().is_none() {
            return;
        }
        let Some(team_id) = self.upload_team(cx) else { return };
        let sent = self.sent_issue(None, cx);
        self.draft.set_state(&sent.text, sent.state.clone(), cx);
        *self.create_after_upload.borrow_mut() = Some(crate::sent_issue::AfterUpload { sent, team_id, jobs: self.images.jobs() });
    }

    /// Where a file uploads to: the Issue tab's board's team, else the
    /// send's.
    fn upload_team(&self, cx: &App) -> Option<String> {
        if self.on_issue_tab(cx) { self.issue_team(cx) } else { self.send_team(cx) }
    }

    /// [`Self::create_issue`]'s files: every one is tried. All up = the
    /// create goes on; else nothing is created, the composer keeps
    /// everything and Retry sends only the rest.
    fn upload_then_create(&mut self, team_id: String, sent: crate::sent_issue::SentIssue, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(transport) = queries::attachment_transport(cx) else {
            crate::action_error::failed_action("create", "the issue", Some("Not signed in.".into()), cx);
            return;
        };
        let jobs = self.images.jobs();
        self.creating = true;
        cx.notify();
        let upload_team = team_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let (landed, failed) = cx
                .background_executor()
                .spawn(async move {
                    composer_images::upload_every(jobs, |filename, content_type, bytes| transport.upload_team_session_file(&upload_team, filename, content_type, bytes))
                })
                .await;
            let alive = this.update_in(cx, |this, window, cx| {
                this.creating = false;
                this.images.note_uploaded(&landed);
                this.upload_teams.extend(landed.iter().map(|(_, id, _)| (id.clone(), team_id.clone())));
                this.save_state(cx);
                if failed.is_empty() {
                    this.create_issue(window, cx);
                } else {
                    let view = cx.entity().downgrade();
                    let retry = move |window: &mut Window, cx: &mut App| {
                        let _ = view.update(cx, |this, cx| this.create_issue(window, cx));
                    };
                    let toast = crate::action_error::failed_uploads(&failed, retry, cx);
                    this.failed_toast = Some(crate::toast::show_dismissible(toast, window, cx));
                }
                cx.notify();
            });
            // The composer closed under the uploads.
            if alive.is_err() {
                sent.create(landed, failed, cx).await;
            }
        })
        .detach();
    }

    // ── the draft ─────────────────────────────────────────────────────────

    /// What reopening restores besides the text (composer-draft.json `state`).
    pub(super) fn draft_state(&self, cx: &App) -> ComposerDraftState {
        let title = self.title.read(cx).value().to_string();
        let issue = self.issue_props.as_ref().map(|props| props.read(cx));
        let has_issue = !title.is_empty() || self.issue_board.is_some();
        ComposerDraftState {
            tab: self.tab_pick.clone(),
            tab_name: self.tab_name.clone().filter(|_| self.tab_pick.is_some()),
            teams: self.team_filter.clone(),
            issue: has_issue.then(|| DraftIssue {
                title,
                team_id: self.issue_team(cx),
                board_id: self.issue_board.clone(),
                status: issue.and_then(|props| props.status.status_id.clone()),
                priority: issue.and_then(|props| priority_number(props.priority)),
                assignee_id: issue.and_then(|props| props.assignee_id.clone()),
                label_ids: issue.map(|props| props.selected_label_ids.clone()).unwrap_or_default(),
            }),
            picks: DraftPicks {
                device_id: self.device.picked.clone(),
                account: self.launch.as_ref().map(|launch| launch.account_key()).filter(|key| !key.is_empty()),
                // An agent tab's model is that agent's pick, not the
                // device launcher's (web `use-new-composer`).
                model: match self.selected_tab(cx).filter(|tab| tab.kind == ComposerTabKind::Agent).and_then(|tab| tab.target_id().map(str::to_string)) {
                    Some(agent) => self.agent_models.get(&agent).cloned(),
                    None => self.launch.as_ref().map(|launch| launch.model_menu(cx).1).filter(|model| !model.is_empty()),
                },
                effort: self.launch.as_ref().map(|launch| launch.composer_menu(cx).effort_picked).filter(|effort| !effort.is_empty()),
                repository_id: self.repo_picked.clone(),
            },
            attachment_ids: self.images.uploaded_ids(),
            expanded: self.expanded,
        }
    }

    /// Write the state with the field's text (debounced like the text).
    pub(super) fn save_state(&mut self, cx: &mut gpui::Context<Self>) {
        if !self.restored {
            return;
        }
        let state = self.draft_state(cx);
        let text = self.input.read(cx).value().to_string();
        self.draft.set_state(&text, state, cx);
    }

    /// The composer has content (composer_has_content: text, a title, a file).
    pub(super) fn has_content(&self, cx: &App) -> bool {
        let text = self.input.read(cx).value().to_string();
        let title = self.title.read(cx).value().to_string();
        domain::new_composer::composer_has_content(&text, Some(&title), &self.images.uploaded_ids()) || !self.images.is_empty()
    }

    /// Restore the `new:` row once the shapes are in: its text follows the
    /// field (FEED-219), its state is clamped to what the viewer has now.
    /// An old `newChat:<team>` row is read once as the text.
    pub(super) fn restore_draft(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        // The drafts must have caught up first: a cached row from an earlier
        // run (deleted since) would come back, and an empty collection still
        // syncing would mark the draft restored with nothing in it.
        if self.restored || !navigation::shapes_ready(cx) || !crate::composer_drafts::ready(cx) {
            return;
        }
        self.restored = true;
        let Some(key) = self.draft.key().map(str::to_string) else { return };
        let raw = crate::composer_drafts::local_state(&key, cx)
            .map(|state| state.to_json())
            .or_else(|| crate::composer_drafts::synced_state(&key, cx));
        if self.input.read(cx).value().trim().is_empty() && !crate::composer_drafts::has_draft(&key, cx) {
            if let Some(team) = self.team_id.clone() {
                let old = domain::composer_draft::Target::new(domain::composer_draft::Kind::NewChat, team.clone()).key();
                if let Some(text) = crate::composer_drafts::synced(&old, cx).filter(|text| !text.trim().is_empty()) {
                    self.input.update(cx, |input, cx| input.set_value(text.clone(), window, cx));
                    self.draft.edited(&text, cx);
                    crate::composer_drafts::write_now(&old, &team, "", cx);
                }
            }
        }
        let Some(raw) = raw else {
            self.save_state(cx);
            return;
        };
        let available = DraftAvailable {
            team_ids: self.filter_teams(cx).into_iter().map(|team| team.id).collect(),
            device_ids: self.device.devices.iter().map(|device| device.device_id.clone()).collect(),
            repository_ids: self.team_repos.iter().map(|repo| repo.id.clone()).collect(),
        };
        let state = draft_rules::restore_state(&raw, &available);
        // An opener's seed outranks the draft's tab.
        if self.tab_pick.is_none() && !self.seeking_device {
            self.tab_pick = state.tab.clone();
            self.tab_name = state.tab_name.clone();
        }
        if state.teams != TeamFilter::All {
            self.set_team_filter(state.teams.clone(), window, cx);
        }
        if let Some(issue) = state.issue.clone() {
            if self.title.read(cx).value().is_empty() && !issue.title.is_empty() {
                let title = issue.title.clone();
                self.title.update(cx, |input, cx| input.set_value(title, window, cx));
            }
            if self.issue_board.is_none() {
                self.issue_board = issue.board_id.clone();
            }
            self.apply_issue_seed(issue, cx);
        }
        if let Some(device) = state.picks.device_id.clone() {
            self.set_device(device, window, cx);
        }
        // An agent tab's model goes back to that agent; a device tab's
        // model and effort to the launcher.
        let restored_agent = state.tab.as_deref().and_then(|tab| tab.strip_prefix("agent:")).map(str::to_string);
        match (restored_agent, state.picks.model.clone()) {
            (Some(agent), Some(model)) => {
                self.agent_models.insert(agent, model);
            }
            (None, model) => {
                let effort = state.picks.effort.clone();
                if let Some(launch) = self.launch.as_mut() {
                    if let Some(model) = model.as_deref() {
                        launch.pick_model(model, window, cx);
                    }
                    if let Some(effort) = effort.as_deref() {
                        launch.pick_effort(effort, window, cx);
                    }
                }
            }
            _ => {}
        }
        self.restore_files(state.attachment_ids.clone(), window, cx);
        if let Some(repo) = state.picks.repository_id.clone() {
            self.repo_seed = Some(repo);
            self.apply_repo_seed();
        }
        if state.expanded && self.in_dialog() {
            self.expanded = true;
            crate::composer_dialog::set_expanded(true, window, cx);
        }
        self.settle_tab(window, cx);
        self.save_state(cx);
        cx.notify();
    }

    /// Drop the draft (a send, Create, `Discard draft`): text, title,
    /// state.
    pub(super) fn discard_draft(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.title.update(cx, |input, cx| input.set_value("", window, cx));
        self.draft.discard(cx);
    }

    /// `···` › Discard draft: empty the composer and drop the row.
    pub(super) fn discard(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        self.images = PendingImages::default();
        if let Some(toast) = self.failed_toast.take() {
            toast.dismiss(cx);
        }
        self.create_after_upload.take();
        self.upload_teams.clear();
        self.clear_subject(cx);
        self.discard_draft(window, cx);
        cx.notify();
    }

    /// Close (the close button, Escape): never discards; content stays as
    /// the draft (`composerDismiss`), the release shows the toast.
    pub(super) fn close_composer(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.draft.leave(cx);
        crate::composer_dialog::close(window, cx);
    }

    /// Expand / collapse the floating composer.
    pub(super) fn toggle_expanded(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.expanded = !self.expanded;
        crate::composer_dialog::set_expanded(self.expanded, window, cx);
        self.save_state(cx);
        cx.notify();
    }

    // ── rendering ─────────────────────────────────────────────────────────

    /// THE TOP ROW: the tabs, `···`, the team filter, expand and close.
    pub(super) fn render_top_row(&self, window: &mut Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let key = if self.in_dialog() { "dialog" } else { "home" };
        let room = window
            .use_keyed_state(SharedString::from(format!("{key}-new-composer-room")), cx, |_, _| Rc::new(crate::new_composer::RowRoom::default()))
            .read(cx)
            .clone();
        let widths: crate::new_composer::TabWidths = window
            .use_keyed_state(SharedString::from(format!("{key}-new-composer-tab-widths")), cx, |_, _| Rc::new(std::cell::RefCell::new(crate::new_composer::TabMeasure::default())))
            .read(cx)
            .clone();
        let tabs = self.new_tabs(cx);
        // #EXP-2974 (`composerRow`): every tab while they all fit, else the
        // three fixed places.
        let steady = room.steady();
        let metrics = widths.borrow().fit_metrics();
        // DEV-ONLY (`EXP_DEV_COMPOSER_MENU=agents`): Home's row grouped, the
        // agent picker open (the `new-composer-agents` capture).
        let dev_agents = !self.in_dialog() && crate::screens::dev_composer_menu_agents();
        let fits = !dev_agents && crate::new_composer::tabs_fit(&tabs.tabs, steady, &|tab| crate::new_composer::header_width(&tab.label, &widths, window), metrics);
        let row = composer_row(&tabs, ComposerFormFactor::Wide, fits);
        let agents = self.tab_agents(cx);
        let icon_cx: &App = cx;
        let icons: std::collections::HashMap<String, String> = tabs
            .tabs
            .iter()
            .map(|tab| (tab.value.clone(), crate::new_composer::tab_icon(tab, &agents, icon_cx)))
            .collect();
        let icon = |tab: &ComposerTab| icons.get(&tab.value).cloned().unwrap_or_default();
        let color = |tab: &ComposerTab| crate::new_composer::tab_icon_color(tab, &agents);
        let view = cx.entity().downgrade();
        let pick: crate::new_composer::OnNewPick = Rc::new({
            let view = view.clone();
            move |value, window, cx| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |this, cx| this.pick_tab(value, window, cx));
                }
            }
        });
        let tabs_el = if row.grouped {
            // The capture opens the picker once the agents are in.
            let dev_open = (dev_agents && self.tab_pick.is_some()).then_some(ComposerTabKind::Agent);
            crate::new_composer::places_element(key, &row.places, &tabs.tabs, &icon, &color, steady, dev_open, pick, window, cx)
        } else {
            let tree = crate::new_composer::tabs_tree(&tabs.tabs, &icon, &color);
            crate::new_composer::tabs_element(key, tree, tabs.selected.clone(), pick, widths)
        };
        let can_discard = self.has_content(cx);
        let more_pick: crate::new_composer::OnNewPick = Rc::new({
            let view = view.clone();
            move |value, window, cx| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |this, cx| {
                        if value == crate::new_composer::DISCARD {
                            this.discard(window, cx);
                        }
                    });
                }
            }
        });
        let more = crate::new_composer::more_menu(key, crate::new_composer::more_props(can_discard), more_pick, cx);
        let teams = self.filter_teams(cx);
        // #EXP-2782 (`teamFilterShown`): the issue and device tabs only; an
        // agent's (the Assistant's, a team agent's) has no team scope.
        let shown = self.selected_tab(cx).is_some_and(|tab| domain::new_composer::team_filter_shown(tab.kind, teams.len()));
        let filter = shown.then(|| {
            let view = view.clone();
            crate::new_composer::team_filter_select(
                key,
                &self.team_filter,
                &teams,
                self.sending,
                // DEV-ONLY (`EXP_DEV_COMPOSER_MENU=teams`): Home's filter
                // starts open, the `new-composer-teams` capture.
                !self.in_dialog() && crate::screens::dev_scope_picker(true),
                Rc::new(move |next, window, cx| {
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |this, cx| this.set_team_filter(next, window, cx));
                    }
                }),
            )
        });
        let end = if self.in_dialog() {
            let (expand, close) = (view.clone(), view);
            crate::new_composer::window_buttons(
                key,
                self.expanded,
                Rc::new(move |window, cx| {
                    if let Some(view) = expand.upgrade() {
                        view.update(cx, |this, cx| this.toggle_expanded(window, cx));
                    }
                }),
                Rc::new(move |window, cx| {
                    if let Some(view) = close.upgrade() {
                        view.update(cx, |this, cx| this.close_composer(window, cx));
                    }
                }),
                cx,
            )
        } else {
            Vec::new()
        };
        crate::new_composer::top_row(key, tabs_el, more, filter, end, room)
    }

    /// The Issue tab's title over the text (kept while another tab shows).
    pub(super) fn render_title(&self) -> AnyElement {
        use gpui_component::input::Textarea;
        div()
            .id(SharedString::from(NEW_COMPOSER.test_ids.title.clone()))
            .w_full()
            .min_w_0()
            .child(Textarea::new(&self.title).appearance(false).text_size(px(16.)).font_weight(gpui::FontWeight::SEMIBOLD).px_0().h_auto())
            .into_any_element()
    }

    /// THE BOTTOM ROW's values for the selected tab (composerBottomRow):
    /// every value THE genUI Select subtle, a read-only one `readOnly`.
    pub(super) fn render_bottom_values(&mut self, cx: &mut gpui::Context<Self>) -> Vec<AnyElement> {
        let Some(tab) = self.selected_tab(cx) else { return Vec::new() };
        let agent = self.selected_agent(cx);
        let pins_model = agent.as_ref().is_some_and(|agent| agent.model.is_some());
        let row = composer_bottom_row(tab.kind, pins_model);
        if tab.kind == ComposerTabKind::Issue {
            return self.render_issue_values(cx);
        }
        // A target that is gone or not in yet has no device, login or model.
        if self.new_tabs(cx).state != ComposerTargetState::Ready {
            return Vec::new();
        }
        let key = "new-composer";
        let runner = self.runner_menu(cx);
        let view = cx.entity().downgrade();
        let (device, account) = self.context_values(cx);
        // #EXP-2746 (phone-runner.json): a phone picked runs its `local`
        // agent: its models, no account and no repository.
        let local = agent.is_none() && self.launch.as_ref().is_some_and(|launch| launch.local().is_some());
        let mut values = Vec::new();
        for field in &row.fields {
            match field.id.as_str() {
                "device" => values.push(device.clone().render()),
                "account" => values.extend(account.clone().map(ContextSelect::render)),
                "model" => match agent.as_ref() {
                    Some(agent) => values.push(self.agent_model_select(key, agent, field.mode, cx).render()),
                    None if local => values.extend(self.local_model_select(key, cx).map(ContextSelect::render)),
                    None => values.push(self.launch_model_select(key, cx).render()),
                },
                "repository" if !local && !runner.repos.is_empty() => {
                    let repos = runner.repos.clone();
                    let view = view.clone();
                    values.push(
                        ContextSelect {
                            key: key.into(),
                            slot: ContextSlot::Repository,
                            accounts: None,
                            options: repos.iter().map(|repo| ContextOption { value: repo.id.clone(), label: repo.full_name.clone(), icon: Some("code".into()), ..Default::default() }).collect(),
                            value: runner.repo_picked.clone().or_else(|| repos.first().map(|repo| repo.id.clone())),
                            placeholder: MENU_REPOSITORY.to_string(),
                            disabled: self.sending,
                            on_pick: Some(Rc::new(move |id, _window, cx| {
                                let Some(repo) = repos.iter().find(|repo| repo.id == id).cloned() else { return };
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |this, cx| {
                                        this.repo_picked = Some(repo.id.clone());
                                        this.chat_repo = Some(repo);
                                        this.save_state(cx);
                                        cx.notify();
                                    });
                                }
                            })),
                        }
                        .render(),
                    );
                }
                _ => {}
            }
        }
        values
    }

    /// The Issue tab's values: the team > board pick FIRST (#48), then
    /// status, priority, assignee, labels.
    fn render_issue_values(&mut self, cx: &mut gpui::Context<Self>) -> Vec<AnyElement> {
        let board_id = self.issue_board_id(cx);
        let board = board_id.as_deref().and_then(|id| Store::global(cx).collections().boards.read(cx).get(id).cloned());
        let only = match &self.team_filter {
            TeamFilter::Teams(ids) if ids.len() == 1 => ids.first().cloned(),
            _ => None,
        };
        let view = cx.entity().downgrade();
        let pill = crate::scope_pill::ScopePill {
            id: "new-composer-issue".into(),
            surface: crate::scope_pill::Surface::Issue,
            value: domain::scope_picker::ScopeValue {
                team_id: board.as_ref().map(|board| board.team_id.clone()),
                board_id: board.as_ref().map(|board| board.id.clone()),
                team_ids: None,
            },
            resolved: None,
            only,
            disabled: self.creating,
            flash: 0,
            host: Some(self.focus_handle.clone()),
            subtle: true,
            on_pick: Rc::new(move |board_id, window, cx| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |this, cx| this.pick_issue_board(board_id, window, cx));
                }
            }),
        };
        let mut values = vec![pill.render(cx)];
        if let Some(props) = self.issue_props.clone() {
            let creating = self.creating;
            values.extend(props.update(cx, |props, cx| props.property_selects("new-composer", creating, cx)));
        }
        values
    }

    /// An agent tab's model value: the definition's pin (read-only), else
    /// this composer's pick, else the conversation's model, else the
    /// device default it runs with. Never a "Default" row: the list is
    /// every model, explicitly.
    fn agent_model_select(&self, key: &str, agent: &domain::rows::AgentDefRow, mode: ComposerFieldMode, cx: &gpui::Context<Self>) -> ContextSelect {
        use coding::CodingAgentExt as _;
        let cli = agent.cli.as_deref().and_then(coding::CodingAgent::parse).unwrap_or(coding::CodingAgent::Claude);
        let conversation = crate::session_data::my_conversation(&agent.id, cx).and_then(|row| row.model).filter(|model| !model.is_empty());
        let current = agent
            .model
            .clone()
            .or_else(|| self.agent_models.get(&agent.id).cloned())
            .or(conversation)
            .unwrap_or_else(|| cli.default_model().to_string());
        let options = model_options(crate::coding_selects::model_choices_for(cli), &current);
        if mode == ComposerFieldMode::Read {
            let label = options.iter().find(|option| option.value == current).map(|option| option.label.clone());
            return ContextSelect::read(key, ContextSlot::Model, label, None, MENU_MODEL.to_string());
        }
        let agent_id = agent.id.clone();
        let weak = cx.entity().downgrade();
        ContextSelect {
            key: key.to_string().into(),
            slot: ContextSlot::Model,
            accounts: None,
            options,
            value: Some(current),
            placeholder: MENU_MODEL.to_string(),
            disabled: self.sending,
            on_pick: Some(Rc::new(move |value, _window, cx| {
                if let Some(view) = weak.upgrade() {
                    view.update(cx, |this, cx| {
                        this.agent_models.insert(agent_id.clone(), value);
                        this.save_state(cx);
                        cx.notify();
                    });
                }
            })),
        }
    }

    /// #EXP-2746 (phone-runner.json): a phone's Model value: every
    /// `localModel` by its label, the ones the phone does not hold
    /// disabled, the pick = the phone's active model; no effort (the
    /// `local` agent has none). `None` = no phone picked.
    pub(super) fn local_model_select(&self, key: &str, cx: &gpui::Context<Self>) -> Option<ContextSelect> {
        let local = self.launch.as_ref()?.local()?;
        let options = crate::composer_context_row::local_model_options(&local.runner.models);
        let placeholder = options.iter().find(|option| option.value == local.model).map_or_else(|| MENU_MODEL.to_string(), |option| option.label.clone());
        let weak = cx.entity().downgrade();
        Some(ContextSelect {
            key: key.to_string().into(),
            slot: ContextSlot::Model,
            accounts: None,
            options,
            value: Some(local.model.clone()).filter(|model| !model.is_empty()),
            placeholder,
            disabled: self.sending,
            on_pick: Some(Rc::new(move |value, window, cx| {
                if let Some(view) = weak.upgrade() {
                    view.update(cx, |this, cx| {
                        ChatScreenView::launch_access(this).pick_model(&value, window, cx);
                        this.save_state(cx);
                        cx.notify();
                    });
                }
            })),
        })
    }

    /// A device tab's model + effort value (new-composer.json `bottomRow.device`,
    /// iOS `modelEffortSelect`): ONE Select over the launcher's picks, a
    /// row per model × effort, the model always explicit (the device
    /// default when nothing is picked), the CLI default effort = the model
    /// alone. A pick moves both the launcher's model and its effort.
    fn launch_model_select(&self, key: &str, cx: &gpui::Context<Self>) -> ContextSelect {
        use coding::CodingAgentExt as _;
        let Some(launch) = self.launch.as_ref() else {
            return ContextSelect::read(key, ContextSlot::Model, None, None, MENU_MODEL.to_string());
        };
        let (models, picked) = launch.model_menu(cx);
        let current = Some(picked).filter(|model| !model.is_empty()).unwrap_or_else(|| launch.agent.default_model().to_string());
        let menu = launch.composer_menu(cx);
        let options = model_effort_options(models, menu.effort_choices, &current);
        // An effort outside the levels reads as the model alone.
        let value = Some(model_effort_value(&current, &menu.effort_picked))
            .filter(|value| options.iter().any(|option| &option.value == value))
            .unwrap_or_else(|| model_effort_value(&current, ""));
        let placeholder = options.iter().find(|option| option.value == value).map(|option| option.label.clone()).unwrap_or_else(|| current.clone());
        let weak = cx.entity().downgrade();
        ContextSelect {
            key: key.to_string().into(),
            slot: ContextSlot::Model,
            accounts: None,
            options,
            value: Some(value),
            placeholder,
            disabled: self.sending,
            on_pick: Some(Rc::new(move |value, window, cx| {
                let Some((model, effort)) = value.split_once('|') else { return };
                let (model, effort) = (model.to_string(), effort.to_string());
                if let Some(view) = weak.upgrade() {
                    view.update(cx, |this, cx| {
                        let launch = ChatScreenView::launch_access(this);
                        launch.pick_model(&model, window, cx);
                        launch.pick_effort(&effort, window, cx);
                        this.save_state(cx);
                        cx.notify();
                    });
                }
            })),
        }
    }

    // ── files ─────────────────────────────────────────────────────────────

    /// The team a send's files upload into (#EXP-1714: an agent's own
    /// team, the global Assistant's personal one; else the chat's).
    pub(super) fn send_team(&self, cx: &App) -> Option<String> {
        self.selected_agent(cx).and_then(|agent| agent.team_id).or_else(|| self.team_id.clone())
    }

    /// #EXP-2696 (composer-draft.json `state.attachmentIds`): every staged
    /// file uploads AT ONCE as an owner-less upload of the team the send
    /// (or the Issue tab's board) goes to, so the draft keeps it by id.
    pub(super) fn upload_early(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.uploading_early {
            return;
        }
        let Some(team_id) = self.upload_team(cx) else { return };
        let jobs = self.images.jobs();
        let fresh: Vec<u64> = jobs.iter().filter(|job| job.uploaded_id.is_none()).map(|job| job.key).collect();
        if fresh.is_empty() {
            return;
        }
        let Some(transport) = queries::attachment_transport(cx) else { return };
        self.uploading_early = true;
        cx.notify();
        let upload_team = team_id.clone();
        let create_after = self.create_after_upload.clone();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    composer_images::upload_every(jobs, |filename, content_type, bytes| transport.upload_team_session_file(&upload_team, filename, content_type, bytes))
                })
                .await;
            let alive = this.update_in(cx, |this, window, cx| {
                this.uploading_early = false;
                let (resolved, failed) = &outcome;
                this.images.note_uploaded(resolved);
                for (key, id, _) in resolved {
                    if fresh.contains(key) {
                        this.upload_teams.insert(id.clone(), team_id.clone());
                    }
                }
                // Create was pressed meanwhile: it takes what landed and
                // sends the rest, and says so when that fails.
                if this.create_after_upload.take().is_some() {
                    this.create_issue(window, cx);
                } else if let Some(file) = failed.first() {
                    log::warn!("[ui] new composer early upload failed: {}", file.reason);
                } else {
                    // A file staged while this ran goes up next.
                    this.upload_early(window, cx);
                }
                this.save_state(cx);
                cx.notify();
            });
            let after = create_after.take();
            if let (true, Some(after)) = (alive.is_err(), after) {
                after.go_on(&team_id, &outcome.0, cx).await;
            }
        })
        .detach();
    }

    /// A kept draft's files back from their ids, in their order (their
    /// markers are in the restored text already).
    fn restore_files(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let have = self.images.uploaded_ids();
        let ids: Vec<String> = ids.into_iter().filter(|id| !have.contains(id)).collect();
        if ids.is_empty() {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let fetched = cx
                .background_executor()
                .spawn(async move {
                    ids.into_iter()
                        .filter_map(|id| match api::attachments::fetch_attachment(&trpc, &id) {
                            Ok((name, content_type, bytes)) => Some((id, name, content_type, bytes)),
                            Err(err) => {
                                log::warn!("[ui] new composer: draft file {id} is gone: {err}");
                                None
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                for (id, name, content_type, bytes) in fetched {
                    this.images.restore_uploaded(id, name, content_type, bytes);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The device and account values (composer-context-row.json, launch):
    /// a Temporary session picks them (THE launch picks), the Assistant and
    /// a team agent read their definition's. #EXP-2746: a phone picked =
    /// no account value (`None`).
    pub(super) fn context_values(&self, cx: &mut gpui::Context<Self>) -> (ContextSelect, Option<ContextSelect>) {
        use crate::composer_context_row as row;
        use domain::composer_context_row::{context_row, ContextAccount, ContextDevice, ContextRecipient, ContextRowInput, COMPOSER_CONTEXT_ROW};
        let copy = &COMPOSER_CONTEXT_ROW.copy;
        let agent = self.selected_agent(cx);
        let recipient = match &agent {
            None => ContextRecipient::Temporary,
            Some(agent) if crate::teams_pick::is_my_assistant(agent, cx) => ContextRecipient::Assistant,
            Some(_) => ContextRecipient::Agent,
        };
        let local = recipient == ContextRecipient::Temporary && self.launch.as_ref().is_some_and(|launch| launch.local().is_some());
        let values = context_row(&ContextRowInput { recipient, multi_team: crate::teams_pick::several_teams(cx), local, ..Default::default() });
        let (agent_device, agent_icon, agent_login) = agent.as_ref().map(|agent| row::agent_runner(agent, cx)).unwrap_or_default();
        let login_placeholder = row::login_placeholder(agent.as_ref().and_then(|agent| agent.cli.as_deref()));
        let runner = self.runner_menu(cx);
        let view = cx.entity().downgrade();
        let key = "new-composer";
        let device = match values.device {
            ContextDevice::Pick | ContextDevice::Move => {
                let options = row::launch_device_options(&runner.devices, cx);
                let none = options.is_empty();
                let view = view.clone();
                ContextSelect {
                    key: key.into(),
                    slot: ContextSlot::Device,
                    accounts: None,
                    options,
                    value: runner.device_picked.clone(),
                    placeholder: if none { copy.no_device.clone() } else { copy.choose_device.clone() },
                    disabled: none || self.sending,
                    on_pick: Some(Rc::new(move |id, window, cx| {
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |this, cx| {
                                this.set_device(id.clone(), window, cx);
                                // A device tab follows its device.
                                if this.selected_tab(cx).is_some_and(|tab| tab.kind == ComposerTabKind::Device) {
                                    this.tab_pick = Some(device_tab(&id));
                                    this.tab_name = None;
                                }
                                this.save_state(cx);
                                cx.notify();
                            });
                        }
                    })),
                }
            }
            ContextDevice::Read => ContextSelect::read(key, ContextSlot::Device, agent_device, agent_icon, copy.no_device.clone()),
        };
        let Some(account) = values.account else { return (device, None) };
        let account = match account {
            ContextAccount::Pick | ContextAccount::Switch => {
                // #EXP-2782: THE account picker (its usage rows), never a
                // plain Select of emails.
                let accounts = runner.accounts.clone();
                ContextSelect::account_pick(
                    key,
                    row::account_rows(&accounts),
                    row::account_value(&accounts, &runner.account_picked),
                    copy.choose_account.clone(),
                    accounts.is_empty() || self.sending,
                    Rc::new(move |key, window, cx| {
                        let Some(option) = accounts.iter().find(|option| option.account_option_key() == key).cloned() else { return };
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |this, cx| {
                                ChatScreenView::launch_access(this).set_account(&option, window, cx);
                                this.save_state(cx);
                                cx.notify();
                            });
                        }
                    }),
                )
            }
            ContextAccount::Read => {
                let mark = agent.as_ref().and_then(|agent| agent.cli.as_deref()).and_then(coding::CodingAgent::parse).map(|cli| row::agent_mark(cli).to_string());
                ContextSelect::read(key, ContextSlot::Account, agent_login, mark, login_placeholder)
            }
        };
        (device, Some(account))
    }

    /// The seed's tab: an opener names it, else a launch (issues, a device,
    /// a team's New › Session) is its device's tab. #EXP-2974: the device it
    /// names, there or not; without one the settled device once the list is
    /// in ([`Self::seeking_device`]).
    pub(super) fn seed_tab(&mut self, seed_tab: Option<String>, device_id: Option<String>, launches: bool) {
        let tab = seed_tab.or_else(|| device_id.as_deref().map(device_tab));
        if tab.is_none() && !launches {
            return;
        }
        self.seeking_device = tab.is_none();
        self.tab_pick = tab;
        self.tab_name = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_priority_round_trips_through_the_state() {
        for priority in domain::IssuePriority::DISPLAY_ORDER {
            assert_eq!(priority_of(priority_number(priority).unwrap()), priority);
        }
        assert_eq!(priority_number(domain::IssuePriority::High), Some(2));
    }

    /// Create files the text without the file markers.
    #[test]
    fn the_description_drops_the_markers() {
        assert_eq!(strip_image_markers("crop [Image #1] here\n[Image #2]\nthanks"), "crop here\n\nthanks");
        assert_eq!(strip_image_markers("  plain  "), "plain");
    }

    /// Every model explicitly, never a "Default" row; a pinned id outside
    /// the list still reads as itself.
    #[test]
    fn the_model_list_is_explicit() {
        let options = model_options(crate::coding_selects::model_choices_for(coding::CodingAgent::Claude), "opus");
        assert!(options.iter().all(|option| !option.value.is_empty() && !option.label.contains("Default")));
        assert_eq!(options.len(), crate::coding_selects::model_choices_for(coding::CodingAgent::Claude).len());
        let pinned = model_options(crate::coding_selects::model_choices_for(coding::CodingAgent::Claude), "claude-x-1");
        assert_eq!(pinned.last().map(|option| option.label.as_str()), Some("claude-x-1"));
    }

    /// Model + effort is ONE Select (iOS `modelEffortSelect`): a row per
    /// model × effort, `model|effort`, the CLI default = the model alone,
    /// never a "Default" / "Effort" row.
    #[test]
    fn model_and_effort_are_one_select() {
        let models = crate::coding_selects::model_choices_for(coding::CodingAgent::Claude);
        let efforts = crate::coding_selects::effort_choices_for(coding::CodingAgent::Claude);
        let options = model_effort_options(models, efforts, "opus");
        assert_eq!(options.len(), models.len() * efforts.len());
        let opus: Vec<(&str, &str)> = options.iter().filter(|option| option.value.starts_with("opus|")).map(|option| (option.value.as_str(), option.label.as_str())).collect();
        assert_eq!(opus.first(), Some(&("opus|", "Opus")));
        assert!(opus.contains(&("opus|high", "Opus · High")));
        assert!(options.iter().all(|option| !option.label.contains("Default") && !option.label.contains("Effort") && !option.label.contains("default")));
        assert_eq!(model_effort_value("opus", ""), "opus|");
        let pinned = model_effort_options(models, efforts, "claude-x-1");
        assert_eq!(pinned.last().map(|option| (option.value.as_str(), option.label.as_str())), Some(("claude-x-1|max", "claude-x-1 · Max")));
    }
}
