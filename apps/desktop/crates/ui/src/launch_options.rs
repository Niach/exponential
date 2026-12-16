//! The ONE agent/model/effort options cluster (EXP-615) — the web
//! `LaunchOptionsPane` twin, shared by every desktop surface that pins how an
//! agent run starts:
//!
//! - Launch: the Agent page composer (EXP-825) and, before it, the start-coding
//!   dialog: the doctor-filtered agent pill strip, the per-agent Model /
//!   Effort selects (S-3: no plan toggle anywhere). This is [`LaunchOptionsSection`], which OWNS that
//!   state and hands out a [`LaunchOptions`] snapshot.
//! - Trigger: [`crate::trigger_editor`]'s launch PINS:
//!   the exact same strip (seeded to the bound device's default agent — no
//!   "Device default" pill since EXP-615), the same choice lists behind the
//!   launch "CLI default" sentinel, and NO toggles (an unattended run never
//!   parks on plan mode).
//!
//! The three dialogs drifted into three different agent pickers before this
//! module existed (a pill strip here, a dropdown there); everything visual
//! lives here now, so they cannot drift again.
//!
//! EXP-694: the cluster renders as ONE inset-grouped stack
//! ([`crate::surface::glass_group`]) — the tabs are its first ROW, the
//! model/effort selects are picker rows, the toggles are switch rows.
//!
//! The state-owning half follows the [`crate::trigger_editor`] idiom: the
//! host keeps a plain field and passes a `fn(&mut V) -> &mut Self` accessor,
//! so the callbacks reach back into it without a second entity.

use gpui::{
    div, App, Context, Div, IntoElement, ParentElement,
    Render, SharedString, Styled, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{select::Select, ActiveTheme as _, Icon};

use coding::{CodingAgent, LaunchOptions};

use crate::coding_selects::{
    choice_select, effort_choices_for, model_choices_for, selected, ChoiceSelect,
};
use crate::icons::ExpIcon;
use crate::surface;

/// The label the model/effort pickers show while nothing is pinned — the
/// run then follows the agent CLI's own defaults, same wording as launch.
pub(crate) const CLI_DEFAULT_LABEL: &str = "CLI default";

// ---------------------------------------------------------------------------
// EXP-792 — the MCP servers multiselect
// ---------------------------------------------------------------------------

/// One team MCP server as the run multiselect offers it, ALREADY resolved
/// against the person's own connection (the server holds it, so it is the
/// same whichever machine the run lands on).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct McpServerOption {
    pub(crate) id: String,
    pub(crate) name: String,
    /// Why the person cannot use it yet ([`mcp_block_reason`]); `None` =
    /// ready. A blocked server is GREYED and never preselected, but stays
    /// pickable: the launch then starts without it (a warning, never a
    /// blocker), so connecting it in Settings before the start is enough.
    pub(crate) blocked: Option<String>,
    /// Seeds the FIRST pick (`enabledByDefault`) — ready servers only.
    pub(crate) enabled_by_default: bool,
    /// The row's glyph + second line come from these
    /// ([`crate::picker::mcp_server_picker::mcp_server_icon`]).
    pub(crate) url: Option<String>,
    pub(crate) command: Option<String>,
    /// #EXP-2079 (agent-settings.json `assistant.chatTeams` (3)): the
    /// server's team, set only when the pick reads SEVERAL teams (the
    /// Assistant's conversation): the row's second line names it.
    pub(crate) team_name: Option<String>,
}

/// The second line of a row of a pick over several teams: its team, then the
/// reason it is not ready (`None` = one team: the row's own line).
pub(crate) fn mcp_team_line(team_name: Option<&str>, blocked: Option<&str>) -> Option<String> {
    let team = team_name?;
    Some(match blocked {
        Some(reason) => format!("{team} · {reason}"),
        None => team.to_string(),
    })
}

/// The options as the shared picker reads them
/// ([`crate::picker::mcp_server_picker::McpPickerServer`]): a blocked
/// server keeps its reason as the second line and stays PICKABLE (the
/// launch then starts without it), so `disabled` is never set — the row
/// only dims (the composer "+" menu's MCP servers picker).
pub(crate) fn mcp_picker_servers(
    servers: &[McpServerOption],
) -> Vec<crate::picker::mcp_server_picker::McpPickerServer> {
    servers
        .iter()
        .map(|server| crate::picker::mcp_server_picker::McpPickerServer {
            id: server.id.clone(),
            name: server.name.clone(),
            url: server.url.clone(),
            command: server.command.clone(),
            description: mcp_team_line(server.team_name.as_deref(), server.blocked.as_deref()).or_else(|| server.blocked.clone()),
            disabled: false,
        })
        .collect()
}

/// The seed of a fresh multiselect: the READY servers flagged
/// `enabledByDefault` (web `preselectMcpServerIds` with no saved pick) — a
/// server you have not connected is never preselected.
pub(crate) fn mcp_default_ids(servers: &[McpServerOption]) -> Vec<String> {
    servers
        .iter()
        .filter(|server| server.enabled_by_default && server.blocked.is_none())
        .map(|server| server.id.clone())
        .collect()
}

/// One step of [`LaunchOptionsSection::set_mcp_servers`]: seed `selected`
/// from `enabled_by_default` on the first non-empty list (once per team,
/// `seeded` flips), otherwise clamp the ticks to the rows still offered.
fn seed_or_clamp_mcp(seeded: &mut bool, selected: &mut Vec<String>, servers: &[McpServerOption]) {
    if !*seeded && !servers.is_empty() {
        *selected = mcp_default_ids(servers);
        *seeded = true;
    } else {
        // A server removed on the web under an open dialog must not
        // reach the launcher as an "unknown server" skip.
        selected.retain(|id| servers.iter().any(|server| &server.id == id));
    }
}

/// #EXP-1660: one team skill as the "+" menu's Skills picker offers it
/// (skills.json `menuRow`: row = name, caption = description).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SkillOption {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) enabled_by_default: bool,
}

impl From<&domain::rows::SkillRow> for SkillOption {
    fn from(row: &domain::rows::SkillRow) -> Self {
        Self {
            id: row.id.clone(),
            name: row.name.clone(),
            description: row.description.clone(),
            enabled_by_default: row.enabled_by_default,
        }
    }
}

/// #EXP-1660: one step of [`LaunchOptionsSection::set_skills`] — the MCP
/// servers' rule (skills.json `preselectCases`): the first non-empty list of
/// a team seeds from the saved pick (clamped) else the Default skills; after
/// that the ticks are only clamped to the skills still offered.
fn seed_or_clamp_skills(
    seeded: &mut bool,
    selected: &mut Vec<String>,
    skills: &[SkillOption],
    saved: Option<&[String]>,
) {
    if !*seeded && !skills.is_empty() {
        let rows: Vec<domain::skills::PreselectSkill> = skills
            .iter()
            .map(|skill| domain::skills::PreselectSkill {
                id: skill.id.clone(),
                name: skill.name.clone(),
                enabled_by_default: skill.enabled_by_default,
            })
            .collect();
        *selected = domain::skills::preselect_skill_ids(&rows, saved);
        *seeded = true;
    } else {
        selected.retain(|id| skills.iter().any(|skill| &skill.id == id));
    }
}

/// The greyed row's caption for a server the person has not connected.
pub(crate) const MCP_CONNECT_FIRST: &str = "Connect first in Settings → MCP servers";
/// … and for one whose sign-in expired or whose refresh failed.
pub(crate) const MCP_RECONNECT_FIRST: &str = "Reconnect first in Settings → MCP servers";

/// EXP-792 — why the person cannot use a server yet (web `mcpNotReadyLabel`
/// plus where to go): `None` when their connection is usable (`connected`)
/// or none is needed (`not_needed`).
pub(crate) fn mcp_block_reason(connection: &api::mcp_servers::McpConnection) -> Option<String> {
    if connection.is_ready() {
        return None;
    }
    Some(match connection.status.as_str() {
        "expired" | "error" => MCP_RECONNECT_FIRST,
        _ => MCP_CONNECT_FIRST,
    }
    .to_string())
}

// ---------------------------------------------------------------------------
// EXP-872 — the ONE account picker
// ---------------------------------------------------------------------------

/// The account options the TARGET machine offers, already flattened across
/// its agents ([`coding::flatten_accounts`]) and clamped to the agents it can
/// actually run. A machine that reports no signed-in login still offers one
/// UNPINNED row per runnable agent (an empty id: the device resolves its
/// profile, or refuses with "Sign in to … first"), named by the agent — the
/// picker must never go empty while there is something to launch.
pub(crate) fn machine_account_options(
    accounts: &coding::agent_accounts::AgentAccounts,
    usage: &coding::agent_usage::AgentUsageMap,
    settings: &coding::Settings,
    available: &[CodingAgent],
) -> Vec<coding::AccountOption> {
    let mut options = coding::flatten_accounts(accounts, usage, Some(settings.default_agent.id()));
    options.retain(|option| available.contains(&option.agent));
    if !options.is_empty() {
        return options;
    }
    available
        .iter()
        .map(|agent| coding::AccountOption {
            id: String::new(),
            agent: *agent,
            email: agent.label().to_string(),
            is_last_used: *agent == settings.default_agent,
            health: coding::Health::Unknown,
            limits: None,
        })
        .collect()
}

/// The picker key for an (agent, account) pair — an unnamed account (`None`)
/// is the agent's unpinned row (an empty id).
pub(crate) fn account_key(agent: CodingAgent, account: Option<&str>) -> String {
    format!("{}:{}", agent.id(), account.unwrap_or_default())
}

/// One pill in the agent strip.
pub(crate) struct AgentPill {
    pub(crate) label: SharedString,
    /// The agent's brand mark; `None` for an unknown newer-contract id.
    pub(crate) icon: Option<ExpIcon>,
}

/// The agents a LAUNCH strip offers (EXP-206): the ones the doctor found
/// installed — including installed-but-signed-out ones (EXP-409). While the
/// report is pending — or when NOTHING is installed — every agent stays
/// visible, so the strip never goes empty and the footer blocker can name the
/// selected agent's failure.
pub(crate) fn pickable_agents(report: Option<&coding::DoctorReport>) -> Vec<CodingAgent> {
    let Some(report) = report else {
        return CodingAgent::ALL.to_vec();
    };
    let runnable = report.installed_agents();
    let unauthed = report.unauthed_agents();
    if runnable.is_empty() && unauthed.is_empty() {
        return CodingAgent::ALL.to_vec();
    }
    // Keep the canonical ALL order regardless of auth state.
    CodingAgent::ALL
        .into_iter()
        .filter(|agent| runnable.contains(agent) || unauthed.contains(agent))
        .collect()
}

/// EXP-749: can `agent` NOT run a session on a machine advertising
/// `acp_agents`? Every machine says which of its agents speak ACP, so an
/// agent missing from the list cannot start a run there.
pub(crate) fn cannot_run_session(acp_agents: &[CodingAgent], agent: CodingAgent) -> bool {
    !acp_agents.contains(&agent)
}

/// EXP-694 — the agent strip as the FIRST ROW of a
/// [`crate::surface::glass_group`]: THE genUI Tabs spanning the row (8px
/// padding, the hairline below drawn by the group), each agent's brand mark
/// before its label. This is what every grouped agent picker (launch,
/// trigger pins, device defaults) leads with.
pub(crate) fn agent_tabs_row<V: Render>(
    id: &'static str,
    pills: Vec<AgentPill>,
    active: Option<usize>,
    on_select: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Div {
    use crate::genui_tabs::{GenuiTabs, TabHeader, TabsOpts, TabsSizing};
    let headers = pills
        .into_iter()
        .enumerate()
        .map(|(ix, pill)| {
            let mut header = TabHeader::new(ix.to_string(), pill.label.to_string());
            if let Some(icon) = pill.icon {
                header = match icon {
                    ExpIcon::Claude | ExpIcon::BrandClaude => header.icon("brand-claude"),
                    ExpIcon::BrandCodex => header.icon("brand-codex"),
                    _ => header,
                };
                // EXP-877: Claude's mark in Anthropic's brand orange.
                if header.icon.as_deref() == Some("brand-claude") {
                    let c = theme::CLAUDE_BRAND.to_rgb();
                    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
                    header.icon_color = Some(format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b)));
                }
            }
            header
        })
        .collect();
    let view = cx.entity().downgrade();
    let on_event = GenuiTabs::on_change(move |value, window, cx| {
        let Ok(ix) = value.parse::<usize>() else { return };
        let _ = view.update(cx, |this, cx| on_select(this, ix, window, cx));
    });
    let tabs = GenuiTabs::new(format!("{id}-agents-{}", cx.entity_id()), format!("{id}-agents"), headers, active.map(|ix| ix.to_string()).unwrap_or_default(), on_event)
        .opts(TabsOpts { fill: true, ..TabsOpts::default() })
        .sizing(TabsSizing::Fill)
        .render();
    div().w_full().p_2().child(tabs)
}

/// The label a pin shows for `picked` — the choice's own label, or the
/// "CLI default" sentinel while nothing is pinned.
fn pin_label(choices: &'static [(&'static str, &'static str)], picked: Option<&str>) -> String {
    picked
        .and_then(|value| {
            choices
                .iter()
                .find(|(_, choice)| *choice == value)
                .map(|(label, _)| (*label).to_string())
        })
        .unwrap_or_else(|| CLI_DEFAULT_LABEL.to_string())
}

/// EXP-825: the composer options row's pin — the chat page's muted `text_xs`
/// ghost with a caret, one word on the line under the card.
pub(crate) fn inline_pin_trigger(id: SharedString, label: String, cx: &App) -> Button {
    inline_pin_trigger_with(id, None, label, cx)
}

/// EXP-862: the same pin with a LEADING GLYPH — the picker rule ×4 is that a
/// value shown with an icon is picked with that icon, so the device pin leads
/// with the machine's glyph (EXP-924: its owner's pick, else its kind) and the
/// account pin with the account mark.
pub(crate) fn inline_pin_trigger_with(
    id: SharedString,
    icon: Option<ExpIcon>,
    label: String,
    cx: &App,
) -> Button {
    use gpui::prelude::FluentBuilder as _;
    Button::new(id)
        .accessibility_label(label.clone())
        .ghost()
        .cursor_pointer()
        .h_auto()
        .px_1()
        .py_0()
        .text_color(cx.theme().muted_foreground)
        .dropdown_caret(true)
        .when_some(icon, |button, icon| {
            button.child(Icon::new(icon).size(gpui::px(12.)))
        })
        .child(div().text_xs().child(SharedString::from(label)))
}

/// The stored glyph NAME for one machine (EXP-924: its own `icon` when it
/// names a device icon, else its kind's default) — resolved off the synced
/// `devices` row, so a picker row and the Devices list wear the same mark.
pub(crate) fn device_glyph_name(device_id: &str, cx: &App) -> &'static str {
    let (icon, is_server, is_phone) = sync::Store::try_global(cx)
        .and_then(|store| {
            store
                .collections()
                .devices
                .read(cx)
                .iter()
                .find(|row| row.device_id.as_deref() == Some(device_id))
                .map(|row| (row.icon.clone(), row.is_server(), row.is_phone()))
        })
        .unwrap_or((None, false, false));
    // #EXP-2746 (cloud-device.json `kindIcons`): a phone without a picked
    // icon reads as one.
    if is_phone && icon.as_deref().is_none_or(|icon| !crate::icons::registry::DEVICE_ICONS.contains(&icon)) {
        return domain::cloud_device::kind_icon(domain::phone_runner::PHONE_KIND);
    }
    crate::icons::device_icon_name(icon.as_deref(), is_server)
}

/// EXP-877 — THE choice pin: `trigger` with a checked-item menu of
/// `choices`, calling `on_pick` with the chosen VALUE. The one place a
/// (label, value) list becomes a dropdown, so the launch pins and the
/// transcript composer's model picker read the same and cannot drift apart.
///
/// `on_pick` takes the host view because every caller writes somewhere on it
/// — a `ChoiceSelect` entity here ([`choice_menu`]), a `/model <alias>`
/// message in the steer viewer.
pub(crate) fn choice_pin<V: Render>(
    trigger: Button,
    choices: &'static [(&'static str, &'static str)],
    picked: String,
    on_pick: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    choice_pin_for(trigger, choices, picked, cx.entity().downgrade(), on_pick)
}

/// [`choice_pin`] for a caller with no `Context<V>` at hand: the host's weak
/// handle is captured up front instead of derived from `cx`.
pub(crate) fn choice_pin_for<V: Render>(
    trigger: Button,
    choices: &'static [(&'static str, &'static str)],
    picked: String,
    view: gpui::WeakEntity<V>,
    on_pick: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement {
    let on_pick = std::rc::Rc::new(on_pick);
    crate::controls::PointerMenu::for_button(trigger, move |mut menu, _window, _cx| {
        for (label, value) in choices {
            let view = view.clone();
            let on_pick = on_pick.clone();
            let value = (*value).to_string();
            let checked = picked == value;
            menu = menu.item(crate::controls::pointer_check_item(
                *label,
                checked,
                move |window, cx| {
                    if let Some(view) = view.upgrade() {
                        let value = value.clone();
                        let on_pick = on_pick.clone();
                        view.update(cx, |view, cx| on_pick(view, &value, window, cx));
                    }
                },
            ));
        }
        menu
    })
}

/// One switch row of an [`AgentDefaultsGroup`]: the label, its state, and
/// what a flip writes back into the host view.
pub(crate) struct DefaultsToggle<V: Render> {
    id: SharedString,
    label: SharedString,
    checked: bool,
    #[allow(clippy::type_complexity)]
    on_click: Box<dyn Fn(&mut V, bool, &mut Context<V>) + 'static>,
}

impl<V: Render> DefaultsToggle<V> {
    pub(crate) fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        checked: bool,
        on_click: impl Fn(&mut V, bool, &mut Context<V>) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked,
            on_click: Box::new(on_click),
        }
    }

    fn row(self, cx: &mut Context<V>) -> Div {
        let on_click = self.on_click;
        surface::glass_toggle_row(
            self.label,
            None,
            crate::controls::web_switch(self.id)
                .checked(self.checked)
                .on_click(cx.listener(move |view: &mut V, on: &bool, _, cx| {
                    on_click(view, *on, cx);
                    cx.notify();
                }))
                .into_any_element(),
            cx,
        )
    }
}

/// EXP-694 S4 — the ONE agent picker every desktop surface renders: a single
/// inset-grouped stack of `[embedded agent tabs] / Model / <effort> /
/// <toggles>`, hairline-divided, no loose controls and no free-floating
/// capsule. The Device settings dialog and Settings → Agents build the same
/// group through this builder; only the STATE behind the selects differs (a
/// per-device defaults map there, the ambient settings here), plus the one
/// row a surface splices in:
///
/// - [`Self::leading`] — between the tabs and Model (the CLI-path row).
///
/// #EXP-1734: no Chat model or Subagent model rows; Model is the ONE default
/// every session runs on.
///
/// EXP-862 dropped the trailing account + usage rows with the device-settings
/// dialog's account block; the composer's own options row is the only launch
/// surface now, and it pins its account inline.
pub(crate) struct AgentDefaultsGroup<V: Render> {
    prefix: &'static str,
    agent: CodingAgent,
    pills: Vec<AgentPill>,
    active: Option<usize>,
    #[allow(clippy::type_complexity)]
    on_select: Box<dyn Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static>,
    model: ChoiceSelect,
    effort: ChoiceSelect,
    toggles: Vec<DefaultsToggle<V>>,
    leading: Vec<Div>,
}

impl<V: Render> AgentDefaultsGroup<V> {
    pub(crate) fn new(
        prefix: &'static str,
        agent: CodingAgent,
        pills: Vec<AgentPill>,
        active: Option<usize>,
        on_select: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
        model: ChoiceSelect,
        effort: ChoiceSelect,
    ) -> Self {
        Self {
            prefix,
            agent,
            pills,
            active,
            on_select: Box::new(on_select),
            model,
            effort,
            toggles: Vec::new(),
            leading: Vec::new(),
        }
    }

    pub(crate) fn toggle(mut self, toggle: DefaultsToggle<V>) -> Self {
        self.toggles.push(toggle);
        self
    }

    pub(crate) fn leading(mut self, rows: Vec<Div>) -> Self {
        self.leading = rows;
        self
    }

    pub(crate) fn render(self, cx: &mut Context<V>) -> Div {
        let Self {
            prefix,
            agent,
            pills,
            active,
            on_select,
            model,
            effort,
            toggles,
            leading,
        } = self;
        let mut rows: Vec<Div> = vec![agent_tabs_row(prefix, pills, active, on_select, cx)];
        rows.extend(leading);
        rows.push(surface::glass_picker_row(
            "Model",
            None,
            surface::glass_picker_select(Select::new(&model), cx).into_any_element(),
            cx,
        ));
        rows.push(surface::glass_picker_row(
            agent.effort_label(),
            None,
            surface::glass_picker_select(Select::new(&effort), cx).into_any_element(),
            cx,
        ));
        for toggle in toggles {
            rows.push(toggle.row(cx));
        }
        surface::glass_group_rows(rows)
    }
}

/// EXP-696: which agent a device settle lands on, byte-for-byte the web
/// `use-launch-options.ts` rule: the machine's OWN default agent when it can
/// actually run there, else the standing pick when that machine can run it,
/// else its first agent. `available` empty (an old row advertising nothing)
/// keeps the standing pick — the blocker names the real reason.
pub(crate) fn settled_agent(
    available: &[CodingAgent],
    device_default: CodingAgent,
    current: CodingAgent,
) -> CodingAgent {
    if available.contains(&device_default) {
        return device_default;
    }
    if available.contains(&current) {
        return current;
    }
    available.first().copied().unwrap_or(current)
}

/// #EXP-2746 (phone-runner.json): a phone's `local` agent as the launch
/// composer runs it: the Model rows (every contract `localModel` by its
/// label, each disabled until the phone holds it) and the model a launch
/// starts on (the phone's active one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LocalRunner {
    pub(crate) models: Vec<domain::phone_runner::LocalModelChoice>,
    pub(crate) seed: String,
}

impl LocalRunner {
    /// Off the phone's synced `devices.models` report.
    pub(crate) fn of(models: Option<&domain::device_models::DeviceModels>) -> Self {
        Self {
            models: domain::phone_runner::local_model_choices(models),
            seed: domain::phone_runner::seed_local_model(models),
        }
    }
}

/// #EXP-2746: the launch cluster's pick while it targets a phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LocalPick {
    pub(crate) runner: LocalRunner,
    /// The picked `localModel` id.
    pub(crate) model: String,
}

impl LocalPick {
    pub(crate) fn new(runner: LocalRunner) -> Self {
        Self { model: runner.seed.clone(), runner }
    }

    /// The phone's report moved (a model landed or left): new rows, the
    /// person's pick kept.
    pub(crate) fn refresh(&mut self, runner: LocalRunner) {
        self.runner = runner;
    }

    /// A Model row pick; a model the phone does not hold is not pickable.
    pub(crate) fn pick(&mut self, value: &str) -> bool {
        let pickable = self.runner.models.iter().any(|model| model.id == value && !model.disabled);
        if pickable {
            self.model = value.to_string();
        }
        pickable
    }
}

/// EXP-696: what a REMOTE target machine advertises — the agent CLIs it can
/// run and the launch defaults it published. A cluster carrying one of these
/// stops consulting the LOCAL doctor and the LOCAL `CodingHub`: neither says
/// anything about another machine (web `use-launch-options.ts`' device
/// settle).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RemoteDefaults {
    pub(crate) agents: Vec<CodingAgent>,
    /// EXP-749: which of those can run a SESSION there; the rest of `agents`
    /// carries the "can't run a session" note. Never a filter.
    pub(crate) acp_agents: Vec<CodingAgent>,
    pub(crate) settings: coding::Settings,
    /// EXP-484/747 B7: the machine's `agent_accounts` payload — WHICH login
    /// each agent CLI runs as there, and its account PROFILES. Empty for a
    /// row that never reported (an older build, or a machine that has not
    /// beaten yet): the account picker then falls back to one row per agent.
    pub(crate) accounts: coding::agent_accounts::AgentAccounts,
    /// EXP-992: the same machine's `agent_usage` payload — the picker's hover
    /// preview draws its bars off it (the active login's numbers ride here
    /// when its profile row carries none).
    pub(crate) usage: coding::agent_usage::AgentUsageMap,
    /// composer-menu.json `conditions.computerUse` ([`computer_use_offered`]):
    /// the machine takes the per-run pick, its switch is on and it can drive;
    /// otherwise the "+" menu has no Computer use row.
    pub(crate) computer_use_offered: bool,
    /// #EXP-2746: `Some` = the machine is a phone running `local`
    /// ([`crate::queries::LaunchDevice::local`]).
    pub(crate) local: Option<LocalRunner>,
}

/// The launch cluster's own state: which agent runs, its
/// model/effort picks and the capability-gated toggles. Seeded from
/// [`coding::Settings`]' per-AGENT fields; switching the agent tab re-seeds
/// everything from that agent's own defaults.
pub(crate) struct LaunchOptionsSection {
    /// The selected agent CLI (EXP-201).
    pub(crate) agent: CodingAgent,
    model: ChoiceSelect,
    effort: ChoiceSelect,
    /// EXP-696: `Some` while the run targets another machine — its agents
    /// and its published defaults replace the local doctor + hub everywhere.
    remote: Option<RemoteDefaults>,
    /// EXP-792: the team's MCP servers, already resolved against the TARGET
    /// machine by whichever surface owns the device pick
    /// ([`Self::set_mcp_servers`]). EMPTY hides the row — a team with no
    /// servers gets no multiselect, exactly like the web's `mcpRow`.
    mcp_servers: Vec<McpServerOption>,
    /// The picked server ids, in registry order.
    mcp_selected: Vec<String>,
    /// Whether [`Self::mcp_selected`] has been seeded from
    /// `enabled_by_default` yet. The seed fires ONCE, on the first non-empty
    /// list: `set_mcp_servers` is called on every render (the blockers
    /// depend on the device pick, which moves), and re-seeding there would
    /// undo the person's ticks under their cursor.
    mcp_seeded: bool,
    /// #EXP-1660: the team's skills (sorted by name) the "+" menu's Skills
    /// picker offers ([`Self::set_skills`]); EMPTY hides the row.
    skills: Vec<SkillOption>,
    /// The team the skills belong to (the saved pick's key).
    skills_team: Option<String>,
    /// The picked skill ids, in list order.
    skills_selected: Vec<String>,
    /// Whether [`Self::skills_selected`] has been seeded for this team.
    skills_seeded: bool,
    /// EXP-747 B7: the agent account PROFILE the run signs in as on the
    /// target machine; `None` = unnamed, the machine's last used login
    /// (EXP-1158).
    account: Option<String>,
    /// EXP-1249: the run's own Computer use pick (the "+" menu toggle);
    /// `None` = untouched, the run follows the target machine's switch
    /// (#EXP-1899: only an opt-out rides out). Cleared on a device switch.
    computer_use: Option<bool>,
    /// #EXP-2746 (phone-runner.json): `Some` while the run targets a phone:
    /// the agent is `local` ([`domain::phone_runner::AGENT_LABEL`]) and
    /// [`Self::agent`] is moot; no account, effort, MCP servers, skills,
    /// computer use or repository.
    local: Option<LocalPick>,
}

impl LaunchOptionsSection {
    /// Seed from this install's LAST USED login (EXP-1158) — which names the
    /// agent too — and that agent's settings defaults.
    pub(crate) fn new(window: &mut Window, cx: &mut App) -> Self {
        let settings = crate::coding_flow::CodingHub::global(cx).read(cx).settings.clone();
        let agent = settings.default_agent;
        let mut this = Self {
            agent,
            model: choice_select(model_choices_for(agent), settings.model_for(agent), window, cx),
            effort: choice_select(
                effort_choices_for(agent),
                settings.effort_for(agent),
                window,
                cx,
            ),
            remote: None,
            mcp_servers: Vec::new(),
            mcp_selected: Vec::new(),
            mcp_seeded: false,
            skills: Vec::new(),
            skills_team: None,
            skills_selected: Vec::new(),
            skills_seeded: false,
            // Settled just below against what the machine reports.
            account: None,
            computer_use: None,
            local: None,
        };
        // …then settle it against what this machine actually reports, so the
        // pin can never SHOW one login while the launch spends another.
        this.settle_account(window, cx);
        this
    }

    /// EXP-792: offer these team MCP servers, already resolved against the
    /// machine the run lands on. Safe to call on every render: it re-points
    /// the blockers (which move with the device pick), clamps a pick whose
    /// row has gone, and seeds `enabled_by_default` exactly once.
    pub(crate) fn set_mcp_servers(&mut self, servers: Vec<McpServerOption>) {
        seed_or_clamp_mcp(&mut self.mcp_seeded, &mut self.mcp_selected, &servers);
        self.mcp_servers = servers;
    }

    /// Forget the seed: the owner switched TEAM, so the next non-empty list
    /// (the new team's servers) seeds `enabled_by_default` again instead of
    /// being clamped against the old team's ticks (which would land every
    /// new server OFF).
    pub(crate) fn reset_mcp_seed(&mut self) {
        self.mcp_seeded = false;
    }

    /// The picker's new set. Kept in REGISTRY order so the launcher's
    /// per-server env positions (`EXP_MCP_TOKEN_<n>`) follow the list the
    /// person sees, not the order they happened to click in; an id the
    /// list no longer offers is dropped.
    pub(crate) fn set_mcp_selected(&mut self, ids: Vec<String>) {
        self.mcp_selected = self
            .mcp_servers
            .iter()
            .filter(|server| ids.iter().any(|id| id == &server.id))
            .map(|server| server.id.clone())
            .collect();
    }

    /// #EXP-1660: offer `team_id`'s skills (sorted). Safe on every render:
    /// a team switch re-seeds from that team's saved pick (else its Default
    /// skills) once its list is non-empty; otherwise the pick is clamped.
    pub(crate) fn set_skills(&mut self, team_id: Option<&str>, skills: Vec<SkillOption>) {
        if self.skills_team.as_deref() != team_id {
            self.skills_team = team_id.map(str::to_string);
            self.skills_seeded = false;
            self.skills_selected.clear();
        }
        let saved = team_id.and_then(crate::ui_prefs::skill_pick);
        seed_or_clamp_skills(&mut self.skills_seeded, &mut self.skills_selected, &skills, saved.as_deref());
        self.skills = skills;
    }

    /// #EXP-1660: the picker's new set, kept in list order and SAVED as the
    /// team's pick (skills.json: every change saved, per team, per client).
    pub(crate) fn set_skills_selected(&mut self, ids: Vec<String>) {
        self.skills_selected = self
            .skills
            .iter()
            .filter(|skill| ids.iter().any(|id| id == &skill.id))
            .map(|skill| skill.id.clone())
            .collect();
        if let Some(team_id) = self.skills_team.as_deref() {
            crate::ui_prefs::set_skill_pick(team_id, &self.skills_selected);
        }
    }

    /// #EXP-1660: what a start sends as `skillIds` (only while non-empty).
    pub(crate) fn skill_ids(&self) -> Option<Vec<String>> {
        Some(self.skills_selected.clone()).filter(|ids| !ids.is_empty())
    }

    /// #EXP-1660: the skills the "+" menu's picker offers and the pick.
    pub(crate) fn skills_menu(&self) -> (Vec<SkillOption>, Vec<String>) {
        (self.skills.clone(), self.skills_selected.clone())
    }

    /// EXP-872: every signed-in login the TARGET machine reports, ACROSS
    /// agents — its own for a remote run, this install's for a local one.
    /// The last used login leads ([`machine_account_options`]).
    pub(crate) fn account_options(&self, cx: &mut App) -> Vec<coding::AccountOption> {
        // #EXP-2746: a phone's local agent has no login.
        if self.local.is_some() {
            return Vec::new();
        }
        let available = self.pickable(cx);
        let settings = self.seed_settings(cx);
        match &self.remote {
            Some(remote) => machine_account_options(
                &remote.accounts,
                &remote.usage,
                &settings,
                &available,
            ),
            None => {
                let (accounts, usage) = crate::device_settings::own_agent_status(cx);
                machine_account_options(&accounts, &usage, &settings, &available)
            }
        }
    }

    /// The key the picker carries for the CURRENT pick.
    pub(crate) fn account_key(&self) -> String {
        account_key(self.agent, self.account.as_deref())
    }

    /// EXP-872: pick a login. It carries its agent, so this IS the agent
    /// switch — model, effort and the toggles re-seed from that agent's
    /// defaults on the target machine exactly as [`Self::set_agent`] does.
    pub(crate) fn set_account(
        &mut self,
        option: &coding::AccountOption,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.agent != option.agent {
            self.agent = option.agent;
            let settings = self.seed_settings(cx);
            self.reseed(&settings, window, cx);
        }
        self.account = option.wire_account();
    }

    /// EXP-1158: seed the pick from the machine's LAST USED login (which also
    /// decides the agent). Falls back to the settle rule when the machine
    /// offers nothing at all. Only a fresh composer and a device switch
    /// settle — an in-progress pick is never yanked.
    fn settle_account(&mut self, window: &mut Window, cx: &mut App) {
        let options = self.account_options(cx);
        match coding::last_used_account_option(&options).cloned() {
            Some(option) => {
                self.agent = option.agent;
                self.account = option.wire_account();
            }
            None => {
                let settings = self.seed_settings(cx);
                let available = self.pickable(cx);
                self.agent = settled_agent(&available, settings.default_agent, self.agent);
                self.account = None;
            }
        }
        let settings = self.seed_settings(cx);
        self.reseed(&settings, window, cx);
    }

    /// The settings the seeds come from: the TARGET machine's published
    /// defaults for a remote run, this install's own for a local one.
    fn seed_settings(&self, cx: &mut App) -> coding::Settings {
        match &self.remote {
            Some(remote) => remote.settings.clone(),
            None => crate::coding_flow::CodingHub::global(cx).read(cx).settings.clone(),
        }
    }

    /// The agents the strip may offer: exactly what a remote target
    /// advertises (EXP-201 — the server re-checks the same list), else the
    /// local doctor's pickable set.
    pub(crate) fn pickable(&self, cx: &mut App) -> Vec<CodingAgent> {
        match &self.remote {
            Some(remote) => remote.agents.clone(),
            None => pickable_agents(
                crate::coding_flow::CodingHub::global(cx)
                    .read(cx)
                    .doctor
                    .report
                    .as_ref(),
            ),
        }
    }

    /// EXP-696: point the cluster at a different machine (`None` = this one)
    /// and RE-SEED off it — the target's own default agent wins, else the
    /// current pick when it can run there, else its first agent; model,
    /// effort and the toggles follow that agent's defaults on that machine.
    /// EXP-1278: unless the new machine has the SAME login — then the pick
    /// carries over whole. The web twin is `use-launch-options.ts`'
    /// device-seed effect.
    pub(crate) fn set_remote(
        &mut self,
        remote: Option<RemoteDefaults>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let current = self.account_key();
        let previous = self
            .account_options(cx)
            .into_iter()
            .find(|option| option.account_option_key() == current);
        self.computer_use = None;
        // #EXP-2746: a phone runs its `local` agent on its active model,
        // nothing else to settle.
        if let Some(runner) = remote.as_ref().and_then(|remote| remote.local.clone()) {
            self.remote = remote;
            self.account = None;
            self.local = Some(LocalPick::new(runner));
            return;
        }
        self.local = None;
        self.remote = remote;
        // Profile ids are per MACHINE, so the login is matched by agent +
        // email; the agent is unchanged, so model, effort and the toggles stay
        // as the person left them.
        let options = self.account_options(cx);
        if let Some(carried) = coding::carried_account_option(&options, previous.as_ref()) {
            self.account = carried.wire_account();
            return;
        }
        // EXP-872: otherwise the new machine's LAST USED login settles both
        // the agent and the login, and the model/effort seeds follow it.
        self.settle_account(window, cx);
    }

    /// Rebuild the model/effort selects + toggles for [`Self::agent`] from
    /// `settings`.
    fn reseed(&mut self, settings: &coding::Settings, window: &mut Window, cx: &mut App) {
        let agent = self.agent;
        self.model = choice_select(model_choices_for(agent), settings.model_for(agent), window, cx);
        self.effort = choice_select(
            effort_choices_for(agent),
            settings.effort_for(agent),
            window,
            cx,
        );
    }

    /// Switch the agent tab (EXP-201): rebuild the model/effort selects from
    /// the agent's own choice lists + settings defaults and re-seed the
    /// toggles (capability-masked).
    pub(crate) fn set_agent(&mut self, agent: CodingAgent, window: &mut Window, cx: &mut App) {
        if self.agent == agent {
            return;
        }
        self.agent = agent;
        // A profile id belongs to ONE agent's config dir — carrying a claude
        // profile onto a codex launch would name a directory that does not
        // exist there.
        self.account = None;
        let settings = self.seed_settings(cx);
        self.reseed(&settings, window, cx);
    }

    /// Keep the selection on a RUNNABLE agent: when the doctor report
    /// (re)lands and the selected agent has no tab anymore — or turned out
    /// signed out (EXP-409) while a runnable sibling exists — hop to the
    /// first runnable agent (mirrors the remote pickers, which only offer the
    /// device's advertised agents).
    pub(crate) fn reconcile_agent(&mut self, window: &mut Window, cx: &mut App) {
        // EXP-696: a remote target's list is authoritative — the local
        // doctor knows nothing about that machine's CLIs.
        if self.local.is_some() {
            return;
        }
        if let Some(remote) = self.remote.clone() {
            if !remote.agents.contains(&self.agent) {
                if let Some(&first) = remote.agents.first() {
                    self.set_agent(first, window, cx);
                }
            }
            return;
        }
        let report = crate::coding_flow::CodingHub::global(cx)
            .read(cx)
            .doctor
            .report
            .clone();
        let runnable = report
            .as_ref()
            .map(|report| report.installed_agents())
            .unwrap_or_default();
        let preferred = if runnable.is_empty() {
            pickable_agents(report.as_ref())
        } else {
            runnable
        };
        if !preferred.contains(&self.agent) {
            if let Some(&first) = preferred.first() {
                self.set_agent(first, window, cx);
            }
        }
    }

    /// The cluster's choices as launch options.
    pub(crate) fn options(&self, cx: &App) -> LaunchOptions {
        LaunchOptions {
            agent: self.agent,
            model: selected(&self.model, cx),
            // Blank = omit the flag.
            effort: selected(&self.effort, cx),
            // S-3: no plan toggle; a launch never enters plan mode.
            plan_mode: false,
            // #EXP-1734: no subagent pick; subagents run on the model.
            subagent_model: String::new(),
            // EXP-792/747 B7: the run's own picks, no longer hardcoded — the
            // launcher resolves the ids against the device's secret store
            // and the account against its profile dirs.
            mcp_server_ids: self.mcp_selected.clone(),
            account: self.account.clone(),
            // #EXP-1899: only an opt-out rides out; none = the run follows
            // the machine's switch.
            computer_use: computer_use_send_key(
                ComputerUseTarget::Temporary,
                self.computer_use_offered(cx),
                computer_use_shown(self.computer_use),
                None,
            ),
            computer_place: Default::default(),
        }
    }

    /// #EXP-1899: the "+" menu offers Computer use for the target machine
    /// (this IDE: its own doctor and switch; this build takes the pick).
    pub(crate) fn computer_use_offered(&self, cx: &App) -> bool {
        match &self.remote {
            Some(remote) => remote.computer_use_offered,
            None => crate::coding_flow::CodingHub::global_ref(cx).is_some_and(|hub| {
                let hub = hub.read(cx);
                computer_use_offered(true, hub.doctor.device.as_ref(), coding::computer_switch::effective(hub.settings.computer_use))
            }),
        }
    }

    /// #EXP-2746: the phone pick while the run targets a phone.
    pub(crate) fn local(&self) -> Option<&LocalPick> {
        self.local.as_ref()
    }

    /// #EXP-2746: the targeted phone's models report moved: new Model rows,
    /// the pick kept.
    pub(crate) fn refresh_local(&mut self, runner: LocalRunner) {
        if let Some(local) = self.local.as_mut() {
            local.refresh(runner);
        }
    }

    /// EXP-1249: the "+" menu's toggle flipped to `on`.
    pub(crate) fn set_computer_use(&mut self, on: bool) {
        self.computer_use = Some(on);
    }

    /// EXP-1249: the "+" menu's Effort pick, into the same select the
    /// grouped cluster edits.
    pub(crate) fn pick_effort(&mut self, value: &str, window: &mut Window, cx: &mut App) {
        set_choice(&self.effort, value, window, cx);
    }

    /// #EXP-1729: seed the picks off an existing session (an ENDED app
    /// editor root): its agent, its own login and model, until a pick here.
    pub(crate) fn seed_from_session(
        &mut self,
        agent: CodingAgent,
        account: Option<String>,
        model: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.agent != agent {
            self.agent = agent;
            let settings = self.seed_settings(cx);
            self.reseed(&settings, window, cx);
        }
        self.account = account.filter(|account| !account.trim().is_empty());
        if let Some(model) = model.filter(|model| !model.trim().is_empty()) {
            set_choice(&self.model, model, window, cx);
        }
    }

    /// S-3: the "+" menu's Model pick (any agent: codex too), into the
    /// same select the grouped cluster edits.
    pub(crate) fn pick_model(&mut self, value: &str, window: &mut Window, cx: &mut App) {
        // #EXP-2746: a phone's model is the local pick.
        if let Some(local) = self.local.as_mut() {
            local.pick(value);
            return;
        }
        set_choice(&self.model, value, window, cx);
    }

    /// S-3: the Model submenu's rows and pick (the picked agent's list).
    pub(crate) fn model_menu(&self, cx: &App) -> (&'static [(&'static str, &'static str)], String) {
        (model_choices_for(self.agent), selected(&self.model, cx))
    }

    /// EXP-792: the servers the "+" menu's MCP picker offers and the
    /// current pick (every subject, EXP-1294).
    pub(crate) fn mcp_menu(&self) -> (Vec<McpServerOption>, Vec<String>) {
        (self.mcp_servers.clone(), self.mcp_selected.clone())
    }

    /// EXP-1249: everything the composer's "+" menu draws, read off the
    /// section in ONE pass — the menu builder runs in the MENU's context, so
    /// it cannot reach back into the host view for a second look.
    pub(crate) fn composer_menu(&self, cx: &App) -> ComposerMenu {
        // #EXP-2746 (composer-menu.json): a phone's local agent has no
        // effort, MCP servers, skills or computer use, so no rows bind.
        if self.local.is_some() {
            return ComposerMenu::local();
        }
        let (mcp_servers, mcp_selected) = self.mcp_menu();
        ComposerMenu {
            local: false,
            effort_label: self.agent.effort_label(),
            effort_choices: effort_choices_for(self.agent),
            effort_picked: selected(&self.effort, cx),
            mcp_servers,
            mcp_selected,
            skills_count: self.skills.len(),
            skills_picked: self.skills_selected.len(),
            computer_use: self
                .computer_use_offered(cx)
                .then(|| computer_use_shown(self.computer_use)),
        }
    }

}

/// EXP-1249 — the composer "+" menu's run options, snapshotted off a
/// [`LaunchOptionsSection`] (the `⋯` overlay EXP-991 drew is gone: its rows
/// moved into the menu).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ComposerMenu {
    /// #EXP-2746: the run targets a phone's `local` agent (no account,
    /// repository, MCP or skills pick; no efforts).
    pub(crate) local: bool,
    pub(crate) effort_label: &'static str,
    pub(crate) effort_choices: &'static [(&'static str, &'static str)],
    pub(crate) effort_picked: String,
    /// Empty hides the MCP servers row.
    pub(crate) mcp_servers: Vec<McpServerOption>,
    pub(crate) mcp_selected: Vec<String>,
    /// #EXP-1660: how many skills the team has (zero hides the Skills row)
    /// and how many are picked (the row's value).
    pub(crate) skills_count: usize,
    pub(crate) skills_picked: usize,
    /// The Computer use toggle's state; `None` hides the row.
    pub(crate) computer_use: Option<bool>,
}

impl ComposerMenu {
    /// #EXP-2746: a phone's `local` agent: nothing binds.
    pub(crate) fn local() -> Self {
        Self {
            local: true,
            effort_label: "Effort",
            effort_choices: &[],
            effort_picked: String::new(),
            mcp_servers: Vec::new(),
            mcp_selected: Vec::new(),
            skills_count: 0,
            skills_picked: 0,
            computer_use: None,
        }
    }

    /// The Effort row's trailing value.
    pub(crate) fn effort_value(&self) -> String {
        pin_label(
            self.effort_choices,
            Some(self.effort_picked.as_str()).filter(|value| !value.is_empty()),
        )
    }

    /// The MCP servers row's trailing value: how many are picked, `None` at
    /// zero (composer-menu.json: no value at zero; the row itself shows
    /// whenever the team has a server).
    pub(crate) fn mcp_value(&self) -> Option<String> {
        (!self.mcp_selected.is_empty()).then(|| self.mcp_selected.len().to_string())
    }

    /// #EXP-1660: the Skills row's value (skills.json `menuValueCases`).
    pub(crate) fn skills_value(&self) -> Option<String> {
        domain::skills::skills_menu_value(self.skills_picked)
    }
}

/// #EXP-1729 (apps.json `editorHeader`, composer-menu.json `account`/`model`:
/// "an app editor's composer, always"): an app editor's held Account and
/// Model picks while it has no root or an ENDED one, snapshotted off the
/// chat's [`LaunchOptionsSection`] (seeded from the editor device's launch
/// defaults exactly like the launch composer) and handed to whichever
/// composer draws the "+". A pick rides the next send ([`Self::apply`]); a
/// LIVE root's rows are the session's own switches instead.
#[derive(Clone)]
pub(crate) struct EditorRunner {
    /// THE launch composer's Account / Model rows' state.
    pub(crate) menu: crate::chat_screen::RunnerMenu,
    pub(crate) picks: EditorPicks,
    pub(crate) on_account: std::rc::Rc<dyn Fn(coding::AccountOption, &mut Window, &mut App)>,
    pub(crate) on_model: std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>,
}

/// #EXP-1729: what an app editor's next send names (plain data: it rides
/// the background send job): the login (`None` = the device's last used),
/// its agent (a new root's `cli`) and the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EditorPicks {
    pub(crate) account: Option<String>,
    pub(crate) agent: CodingAgent,
    pub(crate) model: String,
}

impl EditorPicks {
    /// The picks onto a `sessions.send({appId, …})`; `new_root` = no root
    /// yet, so the login's agent is the run's `cli` too.
    pub(crate) fn apply(&self, input: &mut api::sessions::SendInput, new_root: bool) {
        input.account = self.account.clone();
        input.model = Some(self.model.clone()).filter(|model| !model.trim().is_empty());
        if new_root {
            input.cli = Some(self.agent.id().to_string());
        }
    }
}

impl EditorRunner {
    /// The "+" Account › row: THE launch composer's rows (none while the
    /// device reports no login). #EXP-2782: restored as before #106.
    pub(crate) fn account_row(
        &self,
        menu: gpui_component::menu::PopupMenu,
        test_id: &'static str,
        window: &mut Window,
        cx: &mut gpui::Context<gpui_component::menu::PopupMenu>,
    ) -> gpui_component::menu::PopupMenu {
        if self.menu.accounts.is_empty() {
            return menu;
        }
        self.menu.account_row(menu, test_id, self.on_account.clone(), window, cx)
    }

    /// Off the section: its accounts, its pick, the picked agent's models.
    pub(crate) fn from_section(
        section: &LaunchOptionsSection,
        on_account: std::rc::Rc<dyn Fn(coding::AccountOption, &mut Window, &mut App)>,
        on_model: std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>,
        cx: &mut App,
    ) -> Self {
        let (models, model_picked) = section.model_menu(cx);
        Self {
            menu: crate::chat_screen::RunnerMenu {
                accounts: section.account_options(cx),
                account_picked: section.account_key(),
                models,
                model_picked: model_picked.clone(),
                ..Default::default()
            },
            picks: EditorPicks { account: section.account.clone(), agent: section.agent, model: model_picked },
            on_account,
            on_model,
        }
    }

    /// Everything but the callbacks: a repaint is due only when these differ.
    pub(crate) fn same_as(&self, other: &Self) -> bool {
        self.menu.accounts == other.menu.accounts
            && self.menu.account_picked == other.menu.account_picked
            && self.menu.models == other.menu.models
            && self.menu.model_picked == other.menu.model_picked
            && self.picks == other.picks
    }

    /// The "+" Model › row: THE launch composer's rows.
    pub(crate) fn model_row(
        &self,
        menu: gpui_component::menu::PopupMenu,
        window: &mut Window,
        cx: &mut gpui::Context<gpui_component::menu::PopupMenu>,
    ) -> gpui_component::menu::PopupMenu {
        self.menu.model_row(menu, self.on_model.clone(), window, cx)
    }
}

/// #EXP-1899: the toggle's state — on (the run follows the machine's
/// switch) until the person opts out.
pub(crate) fn computer_use_shown(explicit: Option<bool>) -> bool {
    explicit.unwrap_or(true)
}

/// #EXP-1899 (composer-menu.json `conditions.computerUse`, replayed off
/// `computerUse.offered`): the machine takes the per-run pick (`cap`) AND
/// computer use runs there: its doctor's computer_use row is `ok`/`action`
/// (switch on, it can drive); with no doctor, its switch.
pub(crate) fn computer_use_offered(
    cap: bool,
    doctor: Option<&coding::device_doctor::DeviceDoctor>,
    switch: bool,
) -> bool {
    use coding::device_doctor::{DoctorState, KEY_COMPUTER_USE};
    cap && match doctor {
        Some(doctor) => doctor.items.iter().any(|item| {
            item.key == KEY_COMPUTER_USE
                && matches!(item.state, DoctorState::Ok | DoctorState::Action)
        }),
        None => switch,
    }
}

/// #FEED-316: whom a send's Computer use pick is for
/// (composer-menu.json `computerUse.sendCases` `target`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ComputerUseTarget {
    /// A Temporary session's start: the toggle only opts out.
    Temporary,
    /// A message to an agent: the turn's pick, against its conversation's seed.
    Agent,
}

/// #FEED-316 (composer-menu.json `computerUse.sendCases`, web
/// `computerUseSendKey`): the `computerUse` key a send carries. A Temporary
/// start only ever opts out (`None` = follows the switch); a message to an
/// agent carries its pick only where it differs from the conversation's
/// `seed` (none yet = off); no row = no key.
pub(crate) fn computer_use_send_key(
    target: ComputerUseTarget,
    offered: bool,
    on: bool,
    seed: Option<bool>,
) -> Option<bool> {
    if !offered {
        return None;
    }
    match target {
        ComputerUseTarget::Agent => (on != seed.unwrap_or(false)).then_some(on),
        ComputerUseTarget::Temporary => (!on).then_some(false),
    }
}

/// #FEED-316: a send to an agent's Computer use pick (the launch composer
/// with an agent picked, an agent chat's composer): `None` = untouched (the
/// seed shows); cleared back once the synced conversation holds the pick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AgentComputerUse {
    pub(crate) picked: Option<bool>,
    /// Whose conversation the pick is for (a recipient change resets it).
    pub(crate) for_key: u64,
}

impl AgentComputerUse {
    /// The toggle's state over `seed` (the conversation's
    /// `sessions.computer_use`, none yet = off) for `key` (the recipient):
    /// a pick the seed now holds, or one made for another recipient, clears.
    pub(crate) fn settle(&mut self, key: u64, seed: bool) -> bool {
        if self.for_key != key || self.picked == Some(seed) {
            self.picked = None;
            self.for_key = key;
        }
        self.picked.unwrap_or(seed)
    }

    pub(crate) fn pick(&mut self, key: u64, on: bool) {
        self.for_key = key;
        self.picked = Some(on);
    }
}

/// #FEED-316: a send to an agent's Computer use toggle, off its
/// conversation (`None` = none yet): offered while THE agent's own device
/// (the conversation's, else the agent's `defaults.deviceId`) offers it;
/// seeded from the conversation's `computer_use` (none yet = off).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AgentComputerUseSeed {
    pub(crate) offered: bool,
    pub(crate) seed: bool,
}

pub(crate) fn agent_computer_use_seed(
    agent_id: &str,
    conversation: Option<&domain::rows::SessionRow>,
    cx: &App,
) -> AgentComputerUseSeed {
    let device = conversation
        .and_then(|row| row.device_id.clone())
        .filter(|id| !id.is_empty())
        .or_else(|| {
            sync::Store::try_global(cx).and_then(|store| {
                store.collections().agents.read(cx).get(agent_id).and_then(|agent| agent.device_id.clone())
            })
        })
        .unwrap_or_default();
    AgentComputerUseSeed {
        offered: crate::queries::device_computer_use_offered(&device, cx),
        seed: conversation.is_some_and(|row| row.computer_use),
    }
}

/// #FEED-316: a recipient's key for [`AgentComputerUse`].
pub(crate) fn recipient_key(id: &str) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}

/// Write `value` into a model/effort select.
fn set_choice(select: &ChoiceSelect, value: &str, window: &mut Window, cx: &mut App) {
    select.update(cx, |state, cx| {
        state.set_selected_value(&SharedString::from(value.to_string()), window, cx)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(id: &str, name: &str, on_by_default: bool) -> McpServerOption {
        McpServerOption {
            team_name: None,
            id: id.into(),
            name: name.into(),
            blocked: None,
            enabled_by_default: on_by_default,
            ..Default::default()
        }
    }

    /// EXP-792: the shared picker's rows — a blocked server keeps its reason
    /// as the second line but is NEVER disabled (it still toggles; the
    /// launch merely starts without it), and the glyph inputs travel.
    #[test]
    fn the_computer_use_toggle_starts_on_and_only_opts_out() {
        assert!(computer_use_shown(None));
        assert!(!computer_use_shown(Some(false)));
        assert!(computer_use_shown(Some(true)));
    }

    /// #FEED-316: composer-menu.json `computerUse.sendCases`, the table web
    /// replays (`computerUseSendKey`).
    #[test]
    fn computer_use_send_key_per_the_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../packages/domain-contract/fixtures/composer-menu.json"
        ))
        .unwrap();
        let cases = fixture["computerUse"]["sendCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let target = match case["target"].as_str().unwrap() {
                "temporary" => ComputerUseTarget::Temporary,
                "agent" => ComputerUseTarget::Agent,
                other => panic!("unknown target {other}"),
            };
            assert_eq!(
                computer_use_send_key(
                    target,
                    case["offered"].as_bool().unwrap(),
                    case["on"].as_bool().unwrap(),
                    case["seed"].as_bool(),
                ),
                case["expected"].as_bool(),
                "{}",
                case["name"]
            );
        }
    }

    /// #FEED-316: an agent send's pick clears back to the seed once the
    /// synced conversation holds it, and on a recipient change.
    #[test]
    fn the_agent_computer_use_pick_settles_on_the_seed() {
        let mut pick = AgentComputerUse::default();
        let a = recipient_key("agent-a");
        assert!(!pick.settle(a, false), "no conversation yet = off");
        pick.pick(a, true);
        assert!(pick.settle(a, false), "the pick shows over the seed");
        assert!(pick.settle(a, true), "the synced row now holds it");
        assert_eq!(pick.picked, None, "the pick is the seed again");
        pick.pick(a, false);
        assert!(pick.settle(recipient_key("agent-b"), true), "another recipient shows its seed");
        assert_eq!(pick.picked, None, "another recipient resets the pick");
    }

    /// #EXP-1899: composer-menu.json `computerUse.offered`, the same table
    /// web, iOS and Android replay.
    #[test]
    fn computer_use_is_offered_per_the_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../packages/domain-contract/fixtures/composer-menu.json"
        ))
        .unwrap();
        for case in fixture["computerUse"]["offered"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let cap = case["caps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|cap| cap == coding::doctor::COMPUTER_USE_RUN_CAP);
            let doctor = case["doctorState"].as_str().map(|state| {
                crate::device_readiness::parse(Some(&serde_json::json!({
                    "checkedAt": "2026-11-17T09:00:00.000Z",
                    "items": [{ "key": "computer_use", "group": "computer_use", "state": state }],
                })))
                .unwrap()
            });
            let switch = case["launchDefault"].as_bool().unwrap();
            assert_eq!(
                computer_use_offered(cap, doctor.as_ref(), switch),
                case["offered"].as_bool().unwrap(),
                "{name}"
            );
        }
    }

    /// #EXP-2746: a phone's pick starts on its active model, refuses one
    /// it does not hold and survives a report refresh.
    #[test]
    fn a_phone_pick_starts_on_the_active_model_and_skips_missing_ones() {
        let report = |items: serde_json::Value| domain::device_models::DeviceModels::parse(Some(&serde_json::json!({ "items": items })));
        let runner = LocalRunner::of(report(serde_json::json!([
            { "id": "llm.qwen3.5-0.8b", "state": "installed", "active": true },
        ])).as_ref());
        let mut pick = LocalPick::new(runner);
        assert_eq!(pick.model, "qwen3.5-0.8b");
        assert!(!pick.pick("qwen3.5-2b"), "not on the phone");
        assert_eq!(pick.model, "qwen3.5-0.8b");
        pick.refresh(LocalRunner::of(report(serde_json::json!([
            { "id": "llm.qwen3.5-0.8b", "state": "installed", "active": true },
            { "id": "llm.qwen3.5-2b", "state": "installed" },
        ])).as_ref()));
        assert_eq!(pick.model, "qwen3.5-0.8b", "a refresh keeps the pick");
        assert!(pick.pick("qwen3.5-2b"));
        assert_eq!(pick.model, "qwen3.5-2b");
        // Nothing binds for the local agent.
        let menu = ComposerMenu::local();
        assert!(menu.local && menu.effort_choices.is_empty() && menu.computer_use.is_none());
        assert_eq!(menu.skills_count, 0);
        assert!(menu.mcp_servers.is_empty());
    }

    #[test]
    fn composer_menu_values_read_like_the_old_overlay() {
        let menu = ComposerMenu {
            local: false,
            effort_label: "Effort",
            effort_choices: &[("Low", "low"), ("High", "high")],
            effort_picked: "high".into(),
            mcp_servers: vec![server("a", "Linear", true), server("b", "Sentry", false)],
            mcp_selected: vec!["a".into()],
            skills_count: 2,
            skills_picked: 1,
            computer_use: Some(true),
        };
        assert_eq!(menu.effort_value(), "High");
        assert_eq!(menu.mcp_value().as_deref(), Some("1"));
        let none_picked = ComposerMenu { mcp_selected: Vec::new(), ..menu.clone() };
        assert_eq!(none_picked.mcp_value(), None, "no value at zero");
    }

    #[test]
    fn picker_rows_keep_a_blocked_server_pickable() {
        let servers = vec![
            McpServerOption {
                url: Some("https://mcp.linear.app/mcp".into()),
                ..server("a", "Linear", true)
            },
            McpServerOption {
                blocked: Some(MCP_CONNECT_FIRST.to_string()),
                command: Some("npx acme".into()),
                ..server("b", "Local", false)
            },
        ];
        let rows = mcp_picker_servers(&servers);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].url.as_deref(), Some("https://mcp.linear.app/mcp"));
        assert_eq!(rows[0].description, None);
        // #EXP-2079: a pick over several teams names each row's team, then
        // the reason it is not ready.
        let teams: Vec<McpServerOption> = servers
            .iter()
            .cloned()
            .map(|server| McpServerOption { team_name: Some("Acme".into()), ..server })
            .collect();
        let named = mcp_picker_servers(&teams);
        assert_eq!(named[0].description.as_deref(), Some("Acme"));
        assert_eq!(named[1].description, Some(format!("Acme · {MCP_CONNECT_FIRST}")));
        assert_eq!(rows[1].command.as_deref(), Some("npx acme"));
        assert_eq!(rows[1].description.as_deref(), Some(MCP_CONNECT_FIRST));
        assert!(rows.iter().all(|row| !row.disabled));
    }

    /// The seed is `enabledByDefault` (web `preselectMcpServerIds` with no
    /// saved pick), minus every server the person has not connected.
    #[test]
    fn mcp_seed_is_the_default_enabled_set() {
        let mut unconnected = server("d", "Figma", true);
        unconnected.blocked = Some(MCP_CONNECT_FIRST.to_string());
        let servers = vec![
            server("a", "Linear", true),
            server("b", "Notion", false),
            server("c", "Sentry", true),
            unconnected,
        ];
        assert_eq!(mcp_default_ids(&servers), vec!["a".to_string(), "c".to_string()]);
        assert!(mcp_default_ids(&[]).is_empty());
    }

    /// The seed fires once per TEAM: renders in between only clamp (a tick
    /// under the cursor survives), a team switch resets it so the next
    /// team's `enabled_by_default` set lands ON instead of being filtered
    /// out against the old ticks (EXP-825 review).
    #[test]
    fn mcp_seed_resets_on_team_switch() {
        let team_a = vec![server("a", "Linear", true), server("b", "Notion", false)];
        let mut seeded = false;
        let mut selected = Vec::new();
        seed_or_clamp_mcp(&mut seeded, &mut selected, &team_a);
        assert_eq!(selected, vec!["a".to_string()]);
        // The person ticks Notion; the per-render call keeps it.
        selected.push("b".into());
        seed_or_clamp_mcp(&mut seeded, &mut selected, &team_a);
        assert_eq!(selected, vec!["a".to_string(), "b".to_string()]);

        // Team switch: the list is empty while the fetch is out, then the
        // new team's rows arrive.
        let team_b = vec![server("x", "Sentry", false), server("y", "Figma", true)];
        let mut stale = seeded;
        let mut stale_selected = selected.clone();
        seed_or_clamp_mcp(&mut stale, &mut stale_selected, &[]);
        seed_or_clamp_mcp(&mut stale, &mut stale_selected, &team_b);
        assert!(stale_selected.is_empty(), "without the reset every new server lands OFF");

        seeded = false; // `LaunchOptionsSection::reset_mcp_seed`
        seed_or_clamp_mcp(&mut seeded, &mut selected, &[]);
        assert!(selected.is_empty());
        seed_or_clamp_mcp(&mut seeded, &mut selected, &team_b);
        assert_eq!(selected, vec!["y".to_string()]);
        assert!(seeded);
    }

    /// EXP-792: only a usable connection (or none needed) is ready; every
    /// other status greys the row and says where to fix it.
    #[test]
    fn mcp_block_reason_reads_the_callers_connection() {
        let connection = |status: &str| api::mcp_servers::McpConnection {
            status: status.into(),
            expires_at: None,
            error: None,
        };
        assert_eq!(mcp_block_reason(&connection("connected")), None);
        assert_eq!(mcp_block_reason(&connection("not_needed")), None);
        for status in ["not_connected", "future"] {
            assert_eq!(
                mcp_block_reason(&connection(status)).as_deref(),
                Some(MCP_CONNECT_FIRST),
                "{status}"
            );
        }
        for status in ["expired", "error"] {
            assert_eq!(
                mcp_block_reason(&connection(status)).as_deref(),
                Some(MCP_RECONNECT_FIRST),
                "{status}"
            );
        }
    }

    /// EXP-872: the machine's logins flatten into ONE list across agents,
    /// the last used login first, clamped to the agents it can RUN. A machine
    /// that reports no login still offers one row per runnable agent, named
    /// by the agent — the picker never goes empty while there is something to
    /// launch.
    #[test]
    fn account_options_flatten_across_agents_and_never_go_empty() {
        use coding::agent_accounts::{AgentAccount, AgentAccounts, AgentProfileEntry};
        let mut settings = coding::Settings {
            default_agent: CodingAgent::Codex,
            ..coding::Settings::default()
        };
        let mut accounts = AgentAccounts::new();
        accounts.insert(
            "claude".into(),
            AgentAccount {
                signed_in: true,
                profiles: vec![
                    AgentProfileEntry {
                        id: "work".into(),
                        signed_in: true,
                        email: Some("work@x.test".into()),
                        active: true,
                        ..Default::default()
                    },
                    AgentProfileEntry {
                        id: "home".into(),
                        signed_in: true,
                        email: Some("home@x.test".into()),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        );
        accounts.insert(
            "codex".into(),
            AgentAccount {
                signed_in: true,
                email: Some("codex@x.test".into()),
                profiles: vec![AgentProfileEntry {
                    id: "main".into(),
                    signed_in: true,
                    email: Some("codex@x.test".into()),
                    active: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
        );
        let usage = coding::agent_usage::AgentUsageMap::new();
        let all = CodingAgent::ALL.to_vec();
        let options = machine_account_options(&accounts, &usage, &settings, &all);
        assert_eq!(
            options
                .iter()
                .map(|option| option.account_option_key())
                .collect::<Vec<_>>(),
            vec![
                "codex:main".to_string(),
                "claude:work".to_string(),
                "claude:home".to_string(),
            ]
        );
        assert!(options[0].is_last_used);
        // The last used agent's ACTIVE login leads.
        settings.default_agent = CodingAgent::Claude;
        let claude_last = machine_account_options(&accounts, &usage, &settings, &all);
        assert_eq!(claude_last[0].account_option_key(), "claude:work");

        // An agent the machine cannot RUN offers no login.
        let claude_only =
            machine_account_options(&accounts, &usage, &settings, &[CodingAgent::Claude]);
        assert!(claude_only.iter().all(|option| option.agent == CodingAgent::Claude));

        // No login reported at all: one UNPINNED row per runnable agent,
        // named by it (the device resolves the profile, or refuses).
        let bare = machine_account_options(
            &AgentAccounts::new(),
            &usage,
            &settings,
            &[CodingAgent::Claude, CodingAgent::Codex],
        );
        assert_eq!(
            bare.iter().map(|option| option.email.as_str()).collect::<Vec<_>>(),
            vec!["Claude Code", "Codex"]
        );
        assert!(bare[0].is_last_used, "the machine's last used agent leads");
        assert!(bare.iter().all(|option| option.id.is_empty()));
        // Nothing runnable at all is the one empty case (the launch blocker
        // names the reason instead of a dead row).
        assert!(machine_account_options(&AgentAccounts::new(), &usage, &settings, &[]).is_empty());

        // The picker key of an unnamed account is the agent's unpinned row.
        assert_eq!(account_key(CodingAgent::Claude, None), "claude:");
        assert_eq!(account_key(CodingAgent::Codex, Some("work")), "codex:work");
    }

    /// EXP-749: an agent a remote machine has installed but cannot speak ACP
    /// with cannot start a run there (the composer's blocker names it).
    #[test]
    fn an_agent_missing_from_the_acp_list_cannot_run_a_session() {
        assert!(cannot_run_session(&[], CodingAgent::Codex));
        assert!(!cannot_run_session(
            &[CodingAgent::Claude, CodingAgent::Codex],
            CodingAgent::Codex
        ));
    }

    /// EXP-696: the device settle's agent rule (web
    /// `use-launch-options.ts`), which is what keeps a remote start from
    /// asking a machine to run a CLI it does not have.
    #[test]
    fn device_settle_prefers_the_machines_own_default_agent() {
        let all = CodingAgent::ALL.to_vec();
        // The machine's default wins over the standing pick.
        assert_eq!(
            settled_agent(&all, CodingAgent::Codex, CodingAgent::Claude),
            CodingAgent::Codex
        );
        // A default the machine cannot run keeps a still-runnable pick.
        assert_eq!(
            settled_agent(&[CodingAgent::Codex], CodingAgent::Claude, CodingAgent::Codex),
            CodingAgent::Codex
        );
        // Neither runnable → the machine's first agent.
        assert_eq!(
            settled_agent(&[CodingAgent::Codex], CodingAgent::Claude, CodingAgent::Claude),
            CodingAgent::Codex
        );
        // Nothing advertised at all → the standing pick stands (the launch
        // blocker names the reason instead of the picker going blank).
        assert_eq!(
            settled_agent(&[], CodingAgent::Claude, CodingAgent::Codex),
            CodingAgent::Codex
        );
    }
}
