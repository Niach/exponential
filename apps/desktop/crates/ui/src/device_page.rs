//! #EXP-2027 (sidebar-tree.json): a DEVICE's page and its SETTINGS page, the
//! two screens a device row under the sidebar's Devices opens (the Devices
//! page and its card grid are gone).
//!
//! [`DevicePageView`] = `Screen::Device`: the header (glyph, name, version,
//! Online / Offline, Settings), the device's logins with their two limit
//! bars (`Accounts`), every session running on it across the member's teams
//! with each row's team mark on its lead (`Running`). #EXP-2549: THIS
//! device's settings pages (Tools, Coding CLIs, Worktrees, Sessions, Models
//! & voice) live in the Settings dialog's This device group.
//!
//! [`DeviceSettingsPage`] = `Screen::DeviceSettings`: the old Device settings
//! dialog's body ([`crate::device_settings::DeviceSettingsView`]) as a page.
//!
//! Every read is the synced rows: `devices` (the logins and their usage, as
//! `machines.rs` reads them), `sessions` (`device_id` = the steer id of the
//! host), `teams`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    div, px, AnyElement, App, AppContext as _, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled,
    Subscription, Window,
};
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon};

use domain::rows::{DeviceRow, SessionRow};
use domain::session_tree::SessionState;

use crate::controls::PointerMenuButtonExt as _;
use crate::icons::registry;
use crate::navigation::{navigate, Screen};
use crate::usage_bar::{AgentProfileUsageRow, ChipAction};

/// Online-ness is a clock question (`last_seen_at` against the contract
/// window): the page re-renders on this tick as well as on deltas.
const LIVENESS_TICK: std::time::Duration = std::time::Duration::from_secs(10);
/// One limit bar's width (label over the meter).
/// devices-list.json `accountRow.usageWidth`: a login row's usage block.
const ACCOUNT_USAGE_W: f32 = 288.;
const MARK_PX: f32 = 16.;

const COPY_ACCOUNTS: &str = "Accounts";
const COPY_RUNNING: &str = "Running";
const COPY_ONLINE: &str = "Online";
const COPY_THIS_DEVICE: &str = "This device";
const COPY_DEVICE: &str = "Device";
const COPY_ACCOUNT_ACTIONS: &str = "Account actions";

// ---------------------------------------------------------------------------
// Resolving the device
// ---------------------------------------------------------------------------

/// This machine's steer device id (`ede_component::device_id`), read once per
/// data dir and role. `None` without a signed-in app context (tests).
fn own_steer_id(cx: &App) -> Option<String> {
    thread_local! {
        static OWN: RefCell<Option<(PathBuf, bool, String)>> = const { RefCell::new(None) };
    }
    let data_dir = cx.try_global::<crate::session::AuthContext>()?.data_dir.clone();
    // #EXP-2919: signing in can make the computer's service the device.
    let device = crate::ede_component::Role::current().is_device();
    if let Some(hit) = OWN.with(|own| own.borrow().as_ref().filter(|(dir, was, _)| *dir == data_dir && *was == device).map(|(_, _, id)| id.clone())) {
        return Some(hit);
    }
    let id = crate::ede_component::device_id(&data_dir);
    OWN.with(|own| *own.borrow_mut() = Some((data_dir, device, id.clone())));
    Some(id)
}

/// The synced `devices` row of this machine, `None` while it has not synced.
pub(crate) fn this_device_row_id(cx: &App) -> Option<String> {
    let own = own_steer_id(cx)?;
    let store = sync::Store::try_global(cx)?;
    let devices = store.collections().devices.read(cx);
    devices
        .iter()
        .find(|row| row.device_id.as_deref() == Some(own.as_str()))
        .map(|row| row.id.clone())
}

/// The row a screen's `device_id` names: empty = this machine's; else the
/// `devices` row id (a steer device id resolves too).
fn resolve_row(device_id: &str, cx: &App) -> Option<DeviceRow> {
    if device_id.is_empty() {
        let id = this_device_row_id(cx)?;
        return crate::entity_preview::find_device(&id, cx);
    }
    crate::entity_preview::find_device(device_id, cx)
}

/// Whether `device_id` (empty = this one) is the machine this app runs on.
fn is_this_device(device_id: &str, row: Option<&DeviceRow>, cx: &App) -> bool {
    if device_id.is_empty() {
        return true;
    }
    let Some(own) = own_steer_id(cx) else { return false };
    device_id == own || row.and_then(|row| row.device_id.as_deref()) == Some(own.as_str())
}

/// #EXP-2549: whether `device_id` (a `devices` row id or a steer id;
/// empty = this one) names the machine this app runs on.
pub(crate) fn is_this_device_id(device_id: &str, cx: &App) -> bool {
    let row = if device_id.is_empty() { None } else { resolve_row(device_id, cx) };
    is_this_device(device_id, row.as_ref(), cx) || this_device_row_id(cx).as_deref() == Some(device_id)
}

/// A device's display name: its label, else its steer id.
fn row_name(row: &DeviceRow) -> String {
    row.label
        .as_deref()
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(str::to_string)
        .or_else(|| row.device_id.clone())
        .unwrap_or_else(|| COPY_DEVICE.to_string())
}

/// The device's name (the tab title, the page heading); `This device` while
/// this machine's row has not synced, `Device` for any other unsynced id.
pub(crate) fn device_title(device_id: &str, cx: &App) -> SharedString {
    if let Some(row) = resolve_row(device_id, cx) {
        return row_name(&row).into();
    }
    if is_this_device(device_id, None, cx) {
        COPY_THIS_DEVICE.into()
    } else {
        COPY_DEVICE.into()
    }
}

// ---------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------

/// One tree running on a device ([`running_on_device`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RunningRoot {
    pub(crate) root_id: String,
    pub(crate) team_id: Option<String>,
    /// The root's agent CLI (the run mark).
    pub(crate) cli: Option<String>,
    /// `Working`, or `NeedsYou` when one of its sessions there waits on a
    /// person.
    pub(crate) state: SessionState,
    created_at: Option<String>,
}

/// The trees with a live session HOSTED on `device_id` (the steer id) that
/// works (queued or busy) or waits on a person, across every team the rows
/// come from; newest root first, ties by id (a heartbeat never reorders).
pub(crate) fn running_on_device(sessions: &[&SessionRow], device_id: &str) -> Vec<RunningRoot> {
    if device_id.is_empty() {
        return Vec::new();
    }
    let by_id: HashMap<&str, &SessionRow> = sessions.iter().map(|row| (row.id.as_str(), *row)).collect();
    let mut roots: Vec<RunningRoot> = Vec::new();
    for session in sessions.iter().copied() {
        if session.device_id.as_deref() != Some(device_id) || session.is_ended() {
            continue;
        }
        let state = if domain::session_tree::session_asks(session) {
            SessionState::NeedsYou
        } else if session.is_queued() || session.busy {
            SessionState::Working
        } else {
            continue;
        };
        let root_id = session.root_id_or_self();
        let root = by_id.get(root_id).copied().unwrap_or(session);
        match roots.iter_mut().find(|row| row.root_id == root_id) {
            Some(row) => {
                if state == SessionState::NeedsYou {
                    row.state = state;
                }
            }
            None => roots.push(RunningRoot {
                root_id: root_id.to_string(),
                team_id: root.team_id.clone().or_else(|| session.team_id.clone()),
                cli: root.cli.clone(),
                state,
                created_at: root.created_at.clone(),
            }),
        }
    }
    roots.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| a.root_id.cmp(&b.root_id)));
    roots
}

/// #EXP-2250 (devices-list.json `accountRow`): one cell of a login row's
/// usage block, exactly as [`crate::usage_bar::render_usage_mini`] draws it:
/// the wire label, the percent, its tone and the reset caption under the bar
/// (5h and Week only). The web replays the same cases off `miniUsageWindows`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LoginUsageCell {
    pub key: String,
    pub label: String,
    pub percent: u8,
    pub severity: crate::usage_bar::Severity,
    pub caption: Option<String>,
}

pub(crate) fn login_usage_cells(usage: &coding::agent_usage::AgentUsage, now_epoch: i64) -> Vec<LoginUsageCell> {
    crate::usage_bar::mini_windows(usage)
        .into_iter()
        .map(|window| LoginUsageCell {
            caption: crate::usage_bar::mini_window_reset(&window, Some(now_epoch)),
            severity: crate::usage_bar::severity(window.percent),
            key: window.key,
            label: window.label,
            percent: window.percent,
        })
        .collect()
}

/// `<CLI> · <plan>` under a login's email (the CLI alone without a plan).
pub(crate) fn login_subtitle(agent: &str, plan: Option<&str>) -> String {
    let cli = coding::CodingAgent::parse(agent).map(|agent| agent.label().to_string()).unwrap_or_else(|| agent.to_string());
    match plan.map(str::trim).filter(|plan| !plan.is_empty()) {
        Some(plan) => format!("{cli} · {plan}"),
        None => cli,
    }
}

// ---------------------------------------------------------------------------
// Shared pieces
// ---------------------------------------------------------------------------

use crate::scroll_pane::page_title;

/// One row of a section group (the settings rows' rhythm).
fn group_row() -> Div {
    h_flex().w_full().min_w_0().items_center().gap_3().px_4().py_3()
}

// ---------------------------------------------------------------------------
// The device page
// ---------------------------------------------------------------------------

/// The This-device blocks (settings-nav.json `nav.desktopNavs.device`).
/// `Screen::Device` (#EXP-2027).
pub(crate) struct DevicePageView {
    device_id: String,
    scroll: ScrollHandle,
    /// #EXP-2161: a team owner's members list on a device they do not own,
    /// and a `devices.dropAssistantTeam` in flight.
    members: Option<Entity<crate::member_spaces::MemberSpacesList>>,
    owner_busy: bool,
    /// #EXP-2231: a team owner's Sandbox switch (on only) on a device they
    /// do not own.
    sandbox: Option<Entity<crate::device_sandbox::SandboxSection>>,
    _subscriptions: Vec<Subscription>,
}

impl DevicePageView {
    pub(crate) fn new(_window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let mut subscriptions = crate::session_data::observe_session_rows(cx);
        if let Some(store) = sync::Store::try_global(cx) {
            let collections = store.collections().clone();
            subscriptions.push(cx.observe(&collections.devices, |_, _, cx| cx.notify()));
            subscriptions.push(cx.observe(&collections.teams, |_, _, cx| cx.notify()));
        }
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(LIVENESS_TICK).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        })
        .detach();
        Self { device_id: String::new(), scroll: ScrollHandle::new(), members: None, owner_busy: false, sandbox: None, _subscriptions: subscriptions }
    }

    /// Point the page at `device_id` (empty = this device); the same id is a
    /// no-op.
    pub(crate) fn set_device(&mut self, device_id: String, _window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.device_id == device_id {
            return;
        }
        self.device_id = device_id;
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }

    /// #EXP-2161 (member-space.json UI ×4, web `TeamOwnerSpaces`): on a
    /// device the viewer does not own, per team they OWN that opted it in,
    /// the team's heading over the `copy.optIn` switch (off only), then the
    /// members running through it. `None` = no such team.
    fn render_team_owner_spaces(&mut self, row: &DeviceRow, window: &mut Window, cx: &mut gpui::Context<Self>) -> Option<Div> {
        let teams: Vec<(String, String)> = crate::settings::agent_detail::member_teams(cx)
            .into_iter()
            .filter(|(team_id, _)| row.is_assistant_team(team_id) && crate::settings::is_owner(cx, team_id))
            .collect();
        if teams.is_empty() {
            return None;
        }
        let members = match self.members.clone() {
            Some(members) => members,
            None => {
                let members = cx.new(|cx| crate::member_spaces::MemberSpacesList::new(window, cx));
                self.members = Some(members.clone());
                members
            }
        };
        let version = teams.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>().join(",");
        let row_id = row.id.clone();
        members.update(cx, |members, cx| members.set_device(Some(row_id.clone()), version, cx));
        let view = cx.entity().downgrade();
        let mut section = v_flex().id("device-team-owner-spaces").w_full().min_w_0().gap_2();
        for (team_id, name) in teams {
            let (view, row_id, team) = (view.clone(), row_id.clone(), team_id.clone());
            let switch = crate::controls::web_switch(SharedString::from(format!("device-assistants-{team_id}")))
                .checked(true)
                .disabled(self.owner_busy)
                .on_click(move |_, _, cx| {
                    let (view, row_id, team) = (view.clone(), row_id.clone(), team.clone());
                    let _ = view.update(cx, |this, cx| {
                        if this.owner_busy {
                            return;
                        }
                        this.owner_busy = true;
                        cx.notify();
                        let done = cx.entity().downgrade();
                        crate::member_spaces::drop_assistant_team(
                            row_id,
                            team,
                            move |cx| {
                                let _ = done.update(cx, |this, cx| {
                                    this.owner_busy = false;
                                    cx.notify();
                                });
                            },
                            cx,
                        );
                    });
                })
                .into_any_element();
            section = section.child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .child(crate::surface::glass_section_header(name, None, cx))
                    .child(crate::surface::glass_group_rows(vec![crate::surface::glass_toggle_row(
                        domain::member_space::MEMBER_SPACE.copy.opt_in.clone(),
                        None,
                        switch,
                        cx,
                    )])),
            );
        }
        Some(div().w_full().min_w_0().child(section).child(members))
    }

    /// #EXP-2231: the Sandbox group for a team owner, while it is off on a
    /// server shared with a team they own; `None` otherwise.
    fn render_team_owner_sandbox(&mut self, row: &DeviceRow, window: &mut Window, cx: &mut gpui::Context<Self>) -> Option<Entity<crate::device_sandbox::SandboxSection>> {
        let owns_a_team = row.shared_team_ids.iter().any(|team_id| crate::settings::is_owner(cx, team_id));
        if !row.is_server() || row.sandbox || !owns_a_team {
            return None;
        }
        let section = match self.sandbox.clone() {
            Some(section) => section,
            None => {
                let section = cx.new(|cx| crate::device_sandbox::SandboxSection::new("device-page-sandbox", window, cx));
                self.sandbox = Some(section.clone());
                section
            }
        };
        let input = crate::device_sandbox::SandboxInput {
            device_id: row.device_id.clone().unwrap_or_default(),
            row_id: Some(row.id.clone()),
            checked: row.sandbox,
            badge: crate::device_sandbox::row_badge(row, cx),
            hosts: Vec::new(),
            owner: false,
            team_owner: true,
            specimen: false,
            refused: false,
        };
        section.update(cx, |section, cx| section.set_input(input, cx));
        Some(section)
    }

    fn render_header(&self, row: Option<&DeviceRow>, online: bool, mine: bool, cloud: Option<&crate::cloud_device::CloudDeviceView>, cx: &App) -> Div {
        let title = device_title(&self.device_id, cx);
        render_header(row, title, online, mine, cloud, cx)
    }

    fn render_accounts(&self, row: &DeviceRow, online: bool, mine: bool, own: bool, cx: &App) -> Div {
        let me = crate::queries::active_account(cx).map(|account| account.user_id).unwrap_or_default();
        let now_ms = chrono::Utc::now().timestamp_millis();
        let logins = crate::usage_bar::sort_device_logins(crate::usage_bar::agent_profile_usage_rows(
            std::slice::from_ref(row),
            &me,
            |last_seen| crate::device_settings::row_is_online(last_seen, now_ms),
        ));
        // #EXP-2372 (`loginCases`): a suspended own cloud device takes a
        // sign-in too (the `agent_login` queue wakes it).
        let cloud_state = crate::cloud_device::CloudDeviceSource::state_of(row, cx);
        let actionable = mine && (own || domain::cloud_device::login_reachable(online, cloud_state.as_deref()));
        let installed = !row.agent_ids().is_empty() || !row.unauthed_agent_ids().is_empty();
        let device_id = row.device_id.clone().unwrap_or_default();
        let label: SharedString = row_name(row).into();
        let add = (actionable && installed).then(|| {
            let device_id = device_id.clone();
            crate::surface::glass_pill_button("device-page-add-account", crate::surface::PillSize::Sm, cx)
                .icon(registry::UI_ADD)
                .label(crate::machines::COPY_ADD_ACCOUNT)
                .on_click(move |_, window, cx| {
                    crate::agent_login::open_add_account_dialog_for(device_id.clone(), window, cx);
                })
                .into_any_element()
        });
        let muted = cx.theme().muted_foreground;
        let rows: Vec<Div> = if logins.is_empty() {
            let reported = row.agent_accounts.as_ref().is_some_and(|value| !value.is_null());
            vec![group_row().text_sm().text_color(muted).child(if reported {
                crate::machines::COPY_NO_ACCOUNT
            } else {
                crate::machines::COPY_CHECKING
            })]
        } else {
            logins
                .iter()
                .enumerate()
                .map(|(ix, login)| {
                    login_row(ix, login, LoginTarget { device_id: device_id.clone(), label: label.clone(), own, actionable }, cx)
                })
                .collect()
        };
        v_flex()
            .w_full()
            .min_w_0()
            .child(crate::surface::glass_section_header(COPY_ACCOUNTS, add, cx))
            .child(crate::surface::glass_group_rows(rows))
    }

    fn render_running(&self, row: &DeviceRow, cx: &mut App) -> Div {
        let Some(store) = sync::Store::try_global(cx) else { return div() };
        let collections = store.collections().clone();
        let running = {
            let sessions = collections.sessions.read(cx);
            let rows: Vec<&SessionRow> = sessions.iter().collect();
            running_on_device(&rows, row.device_id.as_deref().unwrap_or_default())
        };
        let teams: HashMap<String, (String, Option<String>)> = collections
            .teams
            .read(cx)
            .iter()
            .map(|team| (team.id.clone(), (team.name.clone(), team.icon_url.clone())))
            .collect();
        let count = div()
            .flex_shrink_0()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(SharedString::from(running.len().to_string()))
            .into_any_element();
        let mut rows: Vec<Div> = Vec::new();
        for (ix, root) in running.iter().enumerate() {
            let title = crate::session_data::session_title_of(&root.root_id, cx).unwrap_or_default();
            let team = root.team_id.as_deref().and_then(|id| teams.get(id)).cloned();
            let row_team = team.as_ref().map(|(name, icon)| crate::user_avatar::RowTeam { name: name.clone().into(), image: crate::user_avatar::team_image(icon.as_deref(), cx) });
            let theme = cx.theme();
            let (muted, hover) = (theme.muted_foreground, theme.list_hover);
            let root_id = root.root_id.clone();
            let trailing = team.map(|(name, _)| {
                div().flex_shrink_0().max_w(px(220.)).truncate().text_sm().text_color(muted).child(SharedString::from(name))
            });
            rows.push(
                div().w_full().child(
                    group_row()
                        .id(("device-page-running", ix))
                        .role(gpui::Role::Link)
                        .aria_label(SharedString::from(title.clone()))
                        .py_2p5()
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .on_click(move |_, window, cx| {
                            let screen = crate::navigation::session_screen_for(&root_id, cx);
                            navigate(window, cx, screen);
                        })
                        .child(crate::user_avatar::with_team_mark(
                            &root.root_id,
                            crate::run_rows::run_mark(crate::run_rows::run_agent(root.cli.as_deref()), root.state, cx),
                            domain::list_item::MARK,
                            row_team.as_ref(),
                            crate::user_avatar::card_ground(),
                            cx,
                        ))
                        .child(div().flex_1().min_w_0().truncate().text_sm().child(SharedString::from(title)))
                        .children(trailing),
                ),
            );
        }
        v_flex()
            .w_full()
            .min_w_0()
            .child(crate::surface::glass_section_header(COPY_RUNNING, Some(count), cx))
            .when(!rows.is_empty(), |this| this.child(crate::surface::glass_group_rows(rows)))
    }
}

/// The page's header: glyph, name, version, Online / Offline, Settings.
/// #EXP-2369: a `cloud` device with a view wears its tier and state badges
/// after the title (no Online / Offline: it is Suspended, never Offline) and
/// the gear opens its menu (Device settings last).
pub(crate) fn render_header(row: Option<&DeviceRow>, title: SharedString, online: bool, mine: bool, cloud: Option<&crate::cloud_device::CloudDeviceView>, cx: &App) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let server = row.is_some_and(|row| row.is_server());
    let picked = row.and_then(|row| row.icon.as_deref());
    let phone = row.is_some_and(|row| row.is_phone()) && picked.is_none();
    let glyph = if cloud.is_some() && picked.is_none() {
        crate::cloud_device::kind_glyph()
    } else if phone {
        crate::icons::registry::icon_by_name(domain::cloud_device::kind_icon("phone")).unwrap_or(crate::icons::registry::UI_DEVICE)
    } else {
        crate::icons::device_icon(picked, server)
    };
    // #EXP-2873 (devices-list.json `signedOut`): wins over every other state.
    let ended = domain::devices_list::signed_out_line(row.is_some_and(|row| row.is_signed_out()), mine);
    let signed_out = ended.is_some();
    let status = h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1p5()
        .text_sm()
        .text_color(if online { theme.foreground.opacity(0.85) } else { muted })
        .child(crate::surface::live_dot(if online { theme::tokens::GREEN.to_hsla() } else { muted }, false))
        .child(if online { COPY_ONLINE } else { crate::machines::COPY_OFFLINE });
    let row_id = row.map(|row| row.id.clone());
    let settings: Option<AnyElement> = match (mine && row.is_some(), cloud) {
        (false, _) => None,
        (true, Some(view)) => Some(crate::cloud_device::gear_button("device-page-settings", view, row_id, cx).into_any_element()),
        (true, None) => {
            let row_id = row_id.unwrap_or_default();
            // #EXP-2109: the page's own icon (header-actions.json `device`).
            Some(
                crate::controls::header_button("device-page-settings", registry::NAV_SETTINGS, domain::sidebar_tree::sidebar_tree_copy().device_settings.clone(), cx)
                    .on_click(move |_, window, cx| {
                        navigate(window, cx, Screen::DeviceSettings { device_id: row_id.clone() });
                    })
                    .into_any_element(),
            )
        }
    };
    // #EXP-2169: THE entity heading (the CI and repo pages' too).
    crate::scroll_pane::page_heading(Icon::new(glyph), title, cx)
        .children(cloud.map(|view| crate::cloud_device::header_badges(view, signed_out, cx)).unwrap_or_default())
        .when_some(row.and_then(|row| row.version.clone()), |this, version| {
            this.child(div().flex_shrink_0().text_sm().text_color(muted).child(SharedString::from(format!("v{version}"))))
        })
        .map(|this| match ended {
            Some(line) => this.child(div().flex_shrink_0().text_sm().text_color(theme::tokens::YELLOW.to_hsla()).child(line)),
            None => this.when(row.is_some() && cloud.is_none(), |this| this.child(status)),
        })
        // #EXP-2231: THE sandbox badge of a shared device (it reads the
        // signed-in viewer: none without a store, the specimens).
        .children(
            row.filter(|_| !signed_out && sync::Store::try_global(cx).is_some())
                .and_then(|row| crate::device_sandbox::row_badge(row, cx))
                .map(|badge| crate::device_sandbox::sandbox_tag(badge, cx)),
        )
        // #EXP-2582 (devices-list.json `saturated`): THE Saturated badge; the
        // IDE has no device cards, this header stands for one (web parity).
        .children(
            row.filter(|_| cloud.is_none())
                .and_then(|row| domain::devices_list::saturated_badge(online, &domain::devices_list::doctor_keys(row.doctor.as_ref())))
                .map(|badge| {
                    let icon = badge.icon.and_then(registry::icon_by_name).unwrap_or(crate::icons::ExpIcon::TriangleAlert);
                    crate::device_sandbox::catalog_badge_variant(badge.text, icon, badge.variant, cx)
                }),
        )
        .child(div().flex_1())
        .children(settings)
}

/// What a login row's actions act on.
struct LoginTarget {
    device_id: String,
    label: SharedString,
    own: bool,
    actionable: bool,
}

/// ONE login: the provider mark, the email over `<CLI> · <plan>`, its two
/// limit bars; its actions behind a hover `⋯` (the old account panel's).
fn login_row(ix: usize, login: &AgentProfileUsageRow, target: LoginTarget, cx: &App) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let mark = match coding::CodingAgent::parse(&login.agent) {
        Some(agent) => crate::coding_selects::agent_mark(agent),
        None => Icon::new(registry::SETTINGS_AGENTS),
    };
    let title = login.email.clone().unwrap_or_else(|| crate::usage_bar::login_label(login));
    let subtitle = login_subtitle(&login.agent, login.plan.as_deref());
    let usage = login.usage.as_ref().filter(|usage| {
        crate::usage_bar::usage_state(!crate::usage_bar::needs_sign_in(login.signed_in, login.health), login.unmonitored, Some(usage)) == crate::usage_bar::UsageState::Ready
    });
    let now_epoch = chrono::Utc::now().timestamp();
    // #EXP-2250: THE mini usage windows (5h, Week, the model window, each
    // window's reset under its bar), the same block the web row draws, at the
    // fixture's width so every login's bars line up.
    let bars = usage.and_then(|usage| {
        let stale = crate::usage_bar::usage_age(Some(usage), now_epoch).is_some();
        let mini = crate::usage_bar::render_usage_mini(usage, Some(now_epoch), cx)?;
        Some(div().flex_shrink_0().w(px(ACCOUNT_USAGE_W)).when(stale, |this| this.opacity(0.5)).child(mini))
    });
    let actions = if target.actionable {
        crate::usage_bar::chip_actions(
            login.signed_in,
            login.health,
            (login.agent == coding::CodingAgent::Claude.id())
                .then_some(login.token_expires_at.as_deref().is_some_and(|at| !at.is_empty())),
        )
    } else {
        Vec::new()
    };
    let group: SharedString = format!("device-page-login-{ix}").into();
    // #EXP-2815: a login that needs a sign-in shows it as its main action,
    // in the open (the card panel's pill), not only behind the hover `⋯`.
    let sign_in = actions.contains(&ChipAction::SignIn).then(|| {
        let on_click = account_action(ChipAction::SignIn, &target, login);
        div().flex_shrink_0().child(
            crate::surface::glass_pill_button(("device-page-login-sign-in", ix), crate::surface::PillSize::Sm, cx)
                .icon(ChipAction::SignIn.icon())
                .label(ChipAction::SignIn.label())
                .on_click(move |_, window, cx| {
                    if let Some(on_click) = on_click.as_ref() {
                        on_click(window, cx);
                    }
                }),
        )
    });
    let menu = (!actions.is_empty()).then(|| {
        let handlers: Vec<(ChipAction, Option<Rc<dyn Fn(&mut Window, &mut App)>>)> =
            actions.iter().map(|action| (*action, account_action(*action, &target, login))).collect();
        div()
            .flex_shrink_0()
            .invisible()
            .group_hover(group.clone(), |style| style.visible())
            .child(
                crate::controls::ghost_icon_button(("device-page-login-actions", ix), Icon::new(registry::UI_MORE), cx)
                    .tooltip(COPY_ACCOUNT_ACTIONS)
                    .pointer_menu(move |menu, _window, cx| {
                        let mut menu = menu;
                        for (action, handler) in handlers.iter().cloned() {
                            menu = menu.item((if action.destructive() {
                                crate::controls::danger_menu_item(action.label(), Icon::new(action.icon()), cx)
                            } else {
                                crate::controls::pointer_label_item(action.label(), false).icon(Icon::new(action.icon()))
                            })
                            .on_click(move |_: &gpui::ClickEvent, window, cx| {
                                if let Some(handler) = handler.as_ref() {
                                    handler(window, cx);
                                }
                            }));
                        }
                        menu
                    }),
            )
    });
    group_row()
        .group(group)
        .child(mark.size(px(MARK_PX)).flex_shrink_0().text_color(muted))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().min_w_0().truncate().text_sm().text_color(theme.foreground).child(SharedString::from(title)))
                .child(
                    h_flex()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(div().min_w_0().truncate().text_xs().text_color(muted).child(SharedString::from(subtitle)))
                        .children(crate::usage_bar::health_badge(login.health, cx)),
                ),
        )
        .children(bars)
        .children(sign_in)
        .children(menu)
}

/// What one login action runs (the old account panel's `account_action`).
fn account_action(
    action: ChipAction,
    target: &LoginTarget,
    login: &AgentProfileUsageRow,
) -> Option<Rc<dyn Fn(&mut Window, &mut App)>> {
    let agent = coding::CodingAgent::parse(&login.agent)?;
    let device_id = target.device_id.clone();
    let device_label = target.label.clone();
    let own = target.own;
    let profile_id = login.profile_id.clone();
    let account_label = SharedString::from(crate::usage_bar::login_label(login));
    Some(Rc::new(move |window: &mut Window, cx: &mut App| match action {
        ChipAction::SignIn => crate::agent_login::sign_in_on_device(
            device_id.clone(),
            device_label.clone(),
            own,
            agent,
            Some(profile_id.clone()),
            window,
            cx,
        ),
        ChipAction::Persist { .. } => crate::agent_login::persist_login_on_device(
            device_id.clone(),
            device_label.clone(),
            own,
            profile_id.clone(),
            window,
            cx,
        ),
        ChipAction::SignOut => crate::agent_account_actions::sign_out_account(
            device_id.clone(),
            device_label.clone(),
            own,
            agent,
            profile_id.clone(),
            account_label.clone(),
            window,
            cx,
        ),
        ChipAction::Remove => crate::agent_account_actions::remove_account(
            device_id.clone(),
            device_label.clone(),
            own,
            agent,
            profile_id.clone(),
            account_label.clone(),
            window,
            cx,
        ),
    }))
}

impl Render for DevicePageView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "DevicePageView").entered();
        let row = resolve_row(&self.device_id, cx);
        let this_device = is_this_device(&self.device_id, row.as_ref(), cx);
        let now_ms = chrono::Utc::now().timestamp_millis();
        let online = row
            .as_ref()
            .is_some_and(|row| crate::device_settings::device_is_online(row, now_ms));
        let me = crate::queries::active_account(cx).map(|account| account.user_id);
        let mine = row.as_ref().and_then(|row| row.user_id.as_deref()).is_some_and(|user| me.as_deref() == Some(user));

        // #EXP-2369: a cloud device = a synced cloud_devices row naming
        // this devices row (never `kind`); its view through THE source.
        crate::cloud_device::CloudDeviceSource::watch(cx);
        let cloud = row.as_ref().and_then(|row| crate::cloud_device::CloudDeviceSource::view(row, cx));
        let mut column = v_flex().gap_6().child(self.render_header(row.as_ref(), online, mine, cloud.as_ref(), cx));
        if let Some(row) = row.as_ref() {
            crate::tab_probe::content("device", window);
            if mine && row.is_signed_out() {
                let origin = crate::machines::server_install_origin(cx);
                column = column.child(crate::device_signed_out::alert("device-page-signed-out", row, cloud.as_ref(), &origin, window, cx));
            }
            if let Some(view) = cloud.as_ref() {
                column = column.child(crate::cloud_device::page_sections("device-page-cloud", view, row.device_id.as_deref(), cx));
            }
            column = column.child(self.render_accounts(row, online, mine, this_device, cx));
            // #EXP-2161: a team owner's off switch on a device they do not own.
            if !mine {
                if let Some(spaces) = self.render_team_owner_spaces(row, window, cx) {
                    column = column.child(spaces);
                }
                // #EXP-2231 (device-sandbox.json toggleCases): an owner of a
                // team the device is shared with may turn the sandbox ON,
                // never off.
                if let Some(sandbox) = self.render_team_owner_sandbox(row, window, cx) {
                    column = column.child(sandbox);
                }
            }
            column = column.child(self.render_running(row, cx));
        }
        // #EXP-2549: This device's settings pages (Tools, Coding CLIs,
        // Worktrees, Sessions, Models & voice) live in the Settings dialog's
        // This device group now.
        crate::scroll_pane::page_scaffold(
            "device-page-scroll",
            &self.scroll,
            // The settings pages' 16px rem (EXP-1557): the This-device blocks
            // are those panes, and the sections around them match.
            div().child(crate::controls::web_rem(column.w_full().min_w_0())),
            window,
            cx,
        )
    }
}

// ---------------------------------------------------------------------------
// The device settings page
// ---------------------------------------------------------------------------

/// `Screen::DeviceSettings` (#EXP-2027): the Device settings body as a page.
pub(crate) struct DeviceSettingsPage {
    device_id: String,
    /// The body, keyed by the `devices` row id it edits.
    body: Option<(String, Entity<crate::device_settings::DeviceSettingsView>)>,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl DeviceSettingsPage {
    pub(crate) fn new(_window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let mut subscriptions = Vec::new();
        if let Some(store) = sync::Store::try_global(cx) {
            let devices = store.collections().devices.clone();
            subscriptions.push(cx.observe(&devices, |_, _, cx| cx.notify()));
        }
        Self { device_id: String::new(), body: None, scroll: ScrollHandle::new(), _subscriptions: subscriptions }
    }

    /// Point the page at `device_id` (empty = this device); the same id is a
    /// no-op.
    pub(crate) fn set_device(&mut self, device_id: String, _window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.device_id == device_id {
            return;
        }
        self.device_id = device_id;
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }
}

impl Render for DeviceSettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "DeviceSettingsPage").entered();
        let row_id = resolve_row(&self.device_id, cx).map(|row| row.id);
        match row_id {
            Some(row_id) if self.body.as_ref().is_none_or(|(at, _)| *at != row_id) => {
                let view = cx.new(|cx| crate::device_settings::DeviceSettingsView::new_page(row_id.clone(), window, cx));
                self.body = Some((row_id, view));
            }
            Some(_) => {}
            None => self.body = None,
        }
        let device_id = self.device_id.clone();
        let back = crate::session_screen::back_link_row(
            "device-settings-back",
            device_title(&self.device_id, cx).to_string(),
            move |window, cx| crate::navigation::go_back_to(window, cx, Screen::Device { device_id: device_id.clone() }),
            cx,
        );
        let body: AnyElement = match self.body.as_ref() {
            Some((_, view)) => view.clone().into_any_element(),
            None => crate::settings::settings_skeleton("device-settings-skeleton", cx),
        };
        let column = v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            // #EXP-2168: THE round back left of the title.
            .child(h_flex().min_w_0().gap_3().items_center().child(back).child(page_title(device_title(&self.device_id, cx), cx)))
            .child(body);
        crate::scroll_pane::page_scaffold(
            "device-settings-page-scroll",
            &self.scroll,
            div().child(crate::controls::web_rem(column)),
            window,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session(value: serde_json::Value) -> SessionRow {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn running_rows_gather_busy_trees_on_the_device_across_teams() {
        let rows = [
            session(json!({"id": "r1", "team_id": "t1", "root_id": "r1", "device_id": "d1", "cli": "claude", "status": "running", "busy": true, "created_at": "2026-11-20T09:00:00.000Z"})),
            // A child on the device keeps its idle root (another device) listed.
            session(json!({"id": "r2", "team_id": "t2", "root_id": "r2", "device_id": "d2", "status": "running", "created_at": "2026-11-20T10:00:00.000Z"})),
            session(json!({"id": "c2", "team_id": "t2", "root_id": "r2", "parent_id": "r2", "device_id": "d1", "status": "queued"})),
            // Idle, ended, or elsewhere: not running here.
            session(json!({"id": "r3", "team_id": "t1", "root_id": "r3", "device_id": "d1", "status": "running", "created_at": "2026-11-20T11:00:00.000Z"})),
            session(json!({"id": "r4", "team_id": "t1", "root_id": "r4", "device_id": "d1", "status": "ended", "busy": true})),
            session(json!({"id": "r5", "team_id": "t1", "root_id": "r5", "device_id": "d2", "status": "running", "busy": true})),
        ];
        let refs: Vec<&SessionRow> = rows.iter().collect();
        let running = running_on_device(&refs, "d1");
        let ids: Vec<(&str, Option<&str>)> = running.iter().map(|row| (row.root_id.as_str(), row.team_id.as_deref())).collect();
        assert_eq!(ids, vec![("r2", Some("t2")), ("r1", Some("t1"))]);
        assert!(running.iter().all(|row| row.state == SessionState::Working));
        assert!(running_on_device(&refs, "").is_empty());
    }

    #[test]
    fn a_tree_waiting_on_a_person_reads_needs_you() {
        let rows = [
            session(json!({"id": "r1", "root_id": "r1", "device_id": "d1", "status": "running", "busy": true})),
            session(json!({"id": "c1", "root_id": "r1", "parent_id": "r1", "device_id": "d1", "status": "running", "needs_input": true})),
        ];
        let refs: Vec<&SessionRow> = rows.iter().collect();
        let running = running_on_device(&refs, "d1");
        assert_eq!(running.len(), 1);
        assert_eq!(running[0].state, SessionState::NeedsYou);
    }

    #[test]
    fn a_login_subtitle_names_the_cli_then_the_plan() {
        assert_eq!(login_subtitle("claude", Some("Max")), "Claude Code · Max");
        assert_eq!(login_subtitle("codex", Some(" ")), "Codex");
        assert_eq!(login_subtitle("other", None), "other");
    }

    #[test]
    fn login_usage_replays_the_account_row_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../packages/domain-contract/fixtures/devices-list.json"
        ))
        .unwrap();
        let row = &fixture["accountRow"];
        assert_eq!(row["usageWidth"].as_f64().unwrap() as f32, ACCOUNT_USAGE_W);
        for case in row["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let usage = crate::usage_bar::parse_agent_usage(&case["usage"]).unwrap();
            let now = crate::comments::parse_epoch(case["now"].as_str().unwrap()).unwrap();
            let cells: Vec<serde_json::Value> = login_usage_cells(&usage, now)
                .into_iter()
                .map(|cell| {
                    json!({
                        "key": cell.key,
                        "label": cell.label,
                        "percent": cell.percent,
                        "tone": match cell.severity {
                            crate::usage_bar::Severity::Normal => "normal",
                            crate::usage_bar::Severity::Warning => "warning",
                            crate::usage_bar::Severity::Danger => "danger",
                        },
                        "caption": cell.caption,
                    })
                })
                .collect();
            assert_eq!(serde_json::Value::Array(cells), case["expect"], "{name}");
            assert_eq!(
                crate::usage_bar::usage_age(Some(&usage), now).is_some(),
                case["dimmed"].as_bool().unwrap(),
                "{name}: dimmed"
            );
        }
    }
}
