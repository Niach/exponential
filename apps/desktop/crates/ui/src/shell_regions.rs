//! #EXP-1725: the IDE's regions on uicore. The sidebar's rows are the shared
//! document (`uicore_docs`, `apps/ede/ui/sidebar.express`) mounted in place: this
//! file gathers what the rows show (`uicore_model::ide`, fixture-locked),
//! feeds it to `/shell/ide` and answers the document's events on the IDE's
//! navigation. A row's glyph stays the IDE's to paint: the data names it
//! `ide:<kind>:<id>` and [`RegionHost::icon_element`] draws the tinted board,
//! the agent's animated mark or a count (#FEED-232: THE count badge,
//! `ide:count:<tone>:<label>`; no dots in the nav).

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use domain::session_tree::SessionState;
use eui_core::theme::Mode;
use eui_gpui::{
    host::{ActionEvent, FunctionCallEvent, HostPlugin},
    view::{ListExternalPhase, SurfaceView},
};
use crate::controls::PointerContextMenuExt as _;
use gpui::{div, prelude::*, AnyElement, AnyWindowHandle, App, Entity, Hsla, SharedString, Window};
use gpui_component::{ActiveTheme as _, Icon, Sizable as _};
use serde_json::{json, Value};
use sync::Store;
use domain::sidebar_folders::{sidebar_entries, sidebar_folder_name, sidebar_folder_open_key, sidebar_move, sidebar_ungroup, SidebarEntry, SidebarEntryKind, SidebarMove, SidebarSection, SidebarWrites};
use uicore_model::ide::{IdeTabInput, ide_sidebar, IdeActiveInput, IdeCount, IdeDeviceInput, IdeItemInput, IdeLayoutEntry, IdePrInput, IdeRepoInput, IdeSidebarInput, IdeTeamInput, IdeTone};

use crate::navigation::{self, active_board_id, navigate, resolved_screen, Navigation, Screen};
use crate::settings::SettingsSection;

/// What the sidebar document draws itself; the rest is the IDE's own until
/// its region moves (the header, the footer). `chats` is eDE's rail list
/// (#EDE-65); the IDE lists its chats under Chats.
const PRUNED: &[&str] = &["header", "switcher_menu", "chats"];

/// #EXP-2124: the Getting started row, under the scrolling rows (the main
/// mount keeps it; the header and footer mounts drop it).
const GETTING_STARTED: &str = "ide_getting_started";

/// The corner: the IDE's footer (the account, the Computer button and the
/// personal settings), mounted on its own under the rail's Getting started
/// entry so the rows above it scroll and the footer stays at the bottom.
const CORNER: &str = "corner";

/// What the footer's mount leaves out: everything but the corner.
const FOOTER_PRUNED: &[&str] = &["header", "switcher_menu", "chats", "ide_nav", "scroll", GETTING_STARTED];

/// The footer's account: the avatar's hue key and label, its decoded image
/// (`None` = signed out: the generic person).
#[derive(Clone, PartialEq)]
pub(crate) struct AccountFace {
    pub(crate) user_id: String,
    pub(crate) label: String,
    pub(crate) image: Option<std::sync::Arc<gpui::Image>>,
}

/// The active account as the footer draws it: the first name only (the full
/// name and email live in Settings › Account; a name-less account takes its
/// email), the profile image from the synced users row.
pub(crate) fn account_face(cx: &mut App) -> Option<AccountFace> {
    let account = crate::queries::active_account(cx)?;
    let label = account.name.clone().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| account.email.clone());
    let image_url = crate::queries::active_user(cx).and_then(|user| user.image);
    let image = crate::user_avatar::cached_avatar_image(cx, image_url.as_deref());
    Some(AccountFace { user_id: account.user_id, label, image })
}

/// A row glyph the IDE paints.
#[derive(Clone, PartialEq)]
enum Glyph {
    Board(domain::rows::Board),
    Agent(domain::session_tree::AgentRow),
    App(crate::apps_view::AppEntry),
    Run(Option<coding::CodingAgent>, SessionState),
    Device { device: String, row: String },
    /// #EXP-2027: a team's mark (its image once loaded, else the team
    /// glyph).
    Team(String, bool),
    /// #EXP-2027: an online device's green dot.
    Online,
    /// #EXP-2369 (cloud-device.json "PRESENCE IN LISTS"): a cloud device that
    /// is not running: its state badge (tone dot + label) in the mark's place.
    CloudState(domain::cloud_device::CloudBadge),
}

/// The mark glyph of a cloud device row drawn by its state.
fn cloud_state_mark(row_id: &str) -> String {
    format!("ide:cloud:{row_id}")
}

/// The screen as the fixture's `<kind>` or `<kind>:<id>`.
fn screen_key(screen: Option<&Screen>, active_board: Option<&str>, cx: &App) -> String {
    match screen {
        Some(Screen::Home) => "home".into(),
        Some(Screen::NeedsYou) => "needs-you".into(),
        Some(Screen::Chats) => "chats".into(),
        Some(Screen::Device { device_id }) => format!("device:{}", if device_id.is_empty() { crate::device_page::this_device_row_id(cx).unwrap_or_default() } else { device_id.clone() }),
        Some(Screen::DeviceSettings { device_id }) => format!("device-settings:{device_id}"),
        Some(Screen::Repository { repository_id }) => format!("repo:{repository_id}"),
        Some(Screen::Drafts) => "drafts".into(),
        Some(Screen::Ci) => "ci".into(),
        Some(Screen::IssueDetail { issue_id }) => format!("issue:{issue_id}"),
        Some(Screen::Chat { session_id }) => format!("chat:{session_id}"),
        Some(Screen::Session { session_id }) => format!("session:{session_id}"),
        Some(Screen::Agent { agent_id }) => format!("agent:{}", crate::agent_screen::resolve_agent_id(agent_id, cx)),
        Some(Screen::AppRun { app } | Screen::App { app }) => format!("app:{app}"),
        Some(Screen::BoardIssues { board_id }) if board_id.is_empty() => format!("board:{}", active_board.unwrap_or_default()),
        Some(Screen::BoardIssues { board_id }) => format!("board:{board_id}"),
        // #EXP-1616: a repo page (Settings › Repositories › one repo) lights
        // that repo's Pull requests rows.
        Some(Screen::Settings) => match crate::sidebar::any_settings_section(cx) {
            Some(crate::settings::SettingsSection::Repository(id)) => format!("repo:{id}"),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

/// A count as the glyph name the hosts paint: `ide:count:<tone>:<label>`.
fn count_icon(label: Option<&str>, tone: &str) -> Value {
    label.map(|label| json!(format!("ide:count:{tone}:{label}"))).unwrap_or(Value::Null)
}

/// `<tone>:<label>` back to THE count badge.
fn parse_count(rest: &str) -> Option<crate::sidebar::RailBadge> {
    uicore_gpui::glyphs::parse_count(rest).map(|(count, tone)| crate::sidebar::RailBadge::Count(count, tone))
}

/// #EXP-1616: an Exponential (`ecode`) PR's repository name, read off its
/// url (`<app>/t/<team>/repos/<name>/pulls/<n>`, `ecode-host.ts`): the
/// repositories list is not synced, the PRs are.
fn ecode_repo_name(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("/t/")?;
    let (_, rest) = rest.split_once("/repos/")?;
    let (name, number) = rest.split_once("/pulls/")?;
    (!name.is_empty() && !name.contains('/') && number.parse::<u64>().is_ok()).then_some(name)
}

/// #EXP-1616: the team's Exponential repositories by name, each with its
/// live PR tree (`repo_pr_tree`, the repo page's).
fn ecode_repos<'a>(team_id: &str, pulls: impl IntoIterator<Item = &'a domain::rows::PullRequestRow>, names: &HashMap<String, String>) -> Vec<IdeRepoInput> {
    use domain::repo_page::{repo_pr_tree, RepoPr};
    let mut repos: std::collections::BTreeMap<(String, String), Vec<RepoPr>> = std::collections::BTreeMap::new();
    let mut sessions: HashMap<String, String> = HashMap::new();
    for pull in pulls {
        if pull.team_id.as_deref().is_some_and(|team| team != team_id) {
            continue;
        }
        let (Some(repo), Some(name)) = (pull.repository_id.as_deref(), pull.url.as_deref().and_then(ecode_repo_name)) else { continue };
        if let Some(root) = pull.root_session_id.as_deref() {
            sessions.insert(pull.id.clone(), root.to_string());
        }
        let name = names.get(repo).map(String::as_str).unwrap_or(name);
        repos.entry((name.to_string(), repo.to_string())).or_default().push(RepoPr::from_row(pull));
    }
    repos
        .into_iter()
        .map(|((name, id), prs)| IdeRepoInput {
            id,
            name,
            prs: repo_pr_tree(&prs).into_iter().map(|row| IdePrInput { session: sessions.get(&row.id).cloned(), id: row.id, identifier: row.identifier, title: row.title, subtitle: row.subtitle, depth: row.depth }).collect(),
        })
        .collect()
}

/// #EXP-1832 / #EXP-2027: the member's synced layout of `team_id`'s ONE
/// mixed list (section `team`).
fn layout_entries(team_id: &str, cx: &App) -> Vec<SidebarEntry> {
    let Some(store) = Store::try_global(cx) else { return Vec::new() };
    sidebar_entries(store.collections().sidebar_layout.read(cx).iter(), team_id, SidebarSection::Team)
}

fn layout_entry(entry: SidebarEntry) -> IdeLayoutEntry {
    IdeLayoutEntry { id: entry.id, kind: entry.kind.as_str().into(), target_id: entry.target_id, parent_id: entry.parent_id, name: entry.name, sort_order: entry.sort_order }
}

/// #EXP-2027: a team's items in the list's default order (the host's:
/// boards, agents, apps, then the placed sessions in entry order).
fn team_items(team: &str, input: &IdeSidebarInput) -> Vec<String> {
    input.teams.iter().find(|t| t.id == team).map(|t| t.items.iter().map(|i| i.id.clone()).collect()).unwrap_or_default()
}

/// #EXP-1832: write one move's rows (`sidebarLayout.save`); the synced shape
/// brings them back.
fn save_layout(team_id: String, writes: SidebarWrites, cx: &mut App) {
    let Some(trpc) = crate::queries::trpc_client(cx) else { return };
    cx.background_executor()
        .spawn(async move {
            let input = api::sidebar_layout::SidebarLayoutSaveInput::new(&team_id, SidebarSection::Team, &writes);
            if let Err(err) = api::sidebar_layout::sidebar_layout_save(&trpc, &input) {
                log::warn!("[ui] sidebarLayout.save(team) failed: {err}");
            }
        })
        .detach();
}

/// #EXP-2027: `Remove from sidebar` (`sidebarLayout.remove`).
fn remove_from_sidebar(target_id: String, cx: &mut App) {
    let Some(trpc) = crate::queries::trpc_client(cx) else { return };
    cx.background_executor()
        .spawn(async move {
            if let Err(err) = api::sidebar_layout::sidebar_layout_remove(&trpc, &target_id) {
                log::warn!("[ui] sidebarLayout.remove failed: {err}");
            }
        })
        .detach();
}

/// #EXP-1832: name a folder (`sidebarLayout.rename`; empty = the default).
fn rename_folder(id: String, name: String, cx: &mut App) {
    let Some(trpc) = crate::queries::trpc_client(cx) else { return };
    cx.background_executor()
        .spawn(async move {
            if let Err(err) = api::sidebar_layout::sidebar_layout_rename(&trpc, &id, &name) {
                log::warn!("[ui] sidebarLayout.rename failed: {err}");
            }
        })
        .detach();
}

/// #EXP-2027: the loaded team marks by team id (`None` = the glyph).
type TeamMarks = HashMap<String, Option<crate::markdown::CachedImage>>;

/// #EXP-2027: the team row's glyph name (the host paints the mark).
pub(crate) fn team_mark_icon(team_id: &str) -> String {
    format!("ide:team:{team_id}")
}

/// #EXP-2027 (sidebar-tree.json): the Devices row's children: the member's
/// own devices, then teammates' servers shared with one of their teams.
fn gather_devices(teams: &[String], glyphs: &mut HashMap<String, Glyph>, cx: &App) -> Vec<IdeDeviceInput> {
    use domain::sidebar_tree::{sidebar_device_rows, SidebarDeviceInput};
    let Some(store) = Store::try_global(cx) else { return Vec::new() };
    let me = crate::queries::active_account(cx).map(|account| account.user_id);
    let now = crate::session_data::now_ms();
    // #EXP-2161 (member-space.json `listed`): a member space is never a device row.
    let rows: Vec<domain::rows::DeviceRow> = store.collections().devices.read(cx).iter().filter(|row| !row.is_space()).cloned().collect();
    let inputs: Vec<SidebarDeviceInput> = rows
        .iter()
        .map(|row| SidebarDeviceInput {
            id: row.id.clone(),
            name: row.label.clone().filter(|l| !l.trim().is_empty()).unwrap_or_else(|| "Device".into()),
            mine: me.is_some() && row.user_id == me,
            online: crate::device_settings::row_is_online(row.last_seen_at.as_deref(), now),
            shared_team_ids: row.shared_team_ids.clone(),
        })
        .map(|mut input| {
            // #EXP-2369 (`devicePresence`): a cloud device that is not
            // running is never online; its badge replaces dot + muting
            // ([`shaped`]).
            if let Some(row) = rows.iter().find(|row| row.id == input.id) {
                let presence = crate::cloud_device::presence(row, input.online, cx);
                input.online = presence.online;
                if let Some(badge) = presence.badge {
                    glyphs.insert(cloud_state_mark(&row.id), Glyph::CloudState(badge));
                }
            }
            input
        })
        .collect();
    sidebar_device_rows(&inputs, teams)
        .into_iter()
        .filter_map(|out| {
            let row = rows.iter().find(|row| row.id == out.id)?;
            let input = inputs.iter().find(|input| input.id == out.id)?;
            let team_mark = out.team_id.as_deref().map(team_mark_icon);
            if let Some(team) = &out.team_id {
                glyphs.entry(team_mark_icon(team)).or_insert_with(|| Glyph::Team(team.clone(), false));
            }
            Some(IdeDeviceInput { id: out.id, name: input.name.clone(), icon: crate::icons::device_icon_name(row.icon.as_deref(), row.is_server()).into(), online: !out.muted, team_mark })
        })
        .collect()
}

/// #EXP-2124: what the row menus read beside the projection.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RowExtras {
    /// The Active roots the viewer may delete (chats.json `menuCases`).
    deletable: std::collections::HashSet<String>,
    /// The device whose name is an Input in place (Rename).
    editing_device: Option<String>,
    /// The Getting started row shows (its checklist is not done).
    getting_started: bool,
    /// #EXP-2171 (sidebar-tree.json `repositoryRow`): each repository row's
    /// trailing side by id.
    repositories: HashMap<String, Option<domain::sidebar_tree::RepositoryTrailing>>,
}

/// Every team's rows as the fixture's input, with the glyphs they name.
fn gather(nav: &Entity<Navigation>, marks: &mut TeamMarks, cx: &mut App) -> (IdeSidebarInput, HashMap<String, Glyph>, RowExtras) {
    let getting_started = crate::getting_started::getting_started_visible(nav, cx);
    let screen = resolved_screen(nav, cx);
    let board = active_board_id(nav, cx);
    gather_at(screen, board, getting_started, marks, cx)
}

/// #EDE-258: the sidebar's input with no window's navigation (no open
/// screen): what eDE's start menu navigates (`ede_feeds`).
pub(crate) fn sidebar_input(cx: &mut App) -> IdeSidebarInput {
    gather_at(None, None, false, &mut TeamMarks::new(), cx).0
}

/// [`gather`] for an open `screen` (and the window's active `board`).
fn gather_at(screen: Option<Screen>, board: Option<String>, getting_started: bool, marks: &mut TeamMarks, cx: &mut App) -> (IdeSidebarInput, HashMap<String, Glyph>, RowExtras) {
    let mut extras = RowExtras { getting_started, ..Default::default() };
    let mut glyphs = HashMap::new();
    glyphs.insert("ide:dot:green".to_string(), Glyph::Online);
    let open_draft = match &screen {
        Some(Screen::IssueDraft { draft_id, .. }) => Some(draft_id.clone()),
        _ => None,
    };
    let mut input = IdeSidebarInput { screen: screen_key(screen.as_ref(), board.as_deref(), cx), devices_open: crate::ui_prefs::sidebar_folder_open(domain::sidebar_tree::SIDEBAR_DEVICES_OPEN_KEY), ..Default::default() };
    let Some(store) = Store::try_global(cx) else { return (input, glyphs, extras) };
    let collections = store.collections().clone();
    // #EXP-2027: every member team (the teams shape never syncs the
    // personal team: `getMemberTeamIds`).
    let all_teams = collections.teams_sorted(cx);
    let shown: Vec<String> = domain::sidebar_tree::sidebar_teams(
        &all_teams.iter().map(|t| domain::sidebar_tree::SidebarTeamInput { id: t.id.clone(), name: t.name.clone(), kind: "team".into() }).collect::<Vec<_>>(),
    );
    input.devices = tracing::trace_span!("rail.devices").in_scope(|| gather_devices(&shown, &mut glyphs, cx));
    // #EXP-2172: the CI row's badge (nav-badges.json `ci`).
    let ci = tracing::trace_span!("rail.ci").in_scope(|| crate::ci_page::ci_badge(cx));
    input.ci = uicore_model::ide::IdeCount {
        count: ci.count,
        tone: if ci.tone == domain::nav_badges::CountBadgeTone::Attention { IdeTone::Attention } else { IdeTone::Muted },
    };
    // #EXP-2124: the viewer's Assistant, the first row (its conversation's
    // badge, the FAB's own read).
    let assistant_span = tracing::trace_span!("rail.assistant").entered();
    input.assistant = tracing::trace_span!("rail.assistant_def").in_scope(|| crate::session_data::my_assistant_anywhere(None, cx)).map(|assistant| {
        let badge = tracing::trace_span!("rail.assistant_conv").in_scope(|| crate::session_data::my_conversation(&assistant.id, cx))
            .map(|conversation| tracing::trace_span!("rail.assistant_badge").in_scope(|| crate::session_data::conversation_badge(&conversation, cx)))
            .unwrap_or(domain::nav_badges::row_badge(0, false));
        uicore_model::ide::IdeAssistantInput {
            name: crate::agent_screen::agent_def_name(&assistant),
            id: assistant.id,
            unread: badge.count,
            needs_you: badge.tone == domain::nav_badges::CountBadgeTone::Attention,
        }
    });
    drop(assistant_span);
    let chats_span = tracing::trace_span!("rail.chats").entered();
    for team in &all_teams {
        input.drafts += crate::drafts::drafts_in_team(&team.id, cx).iter().filter(|d| Some(&d.id) != open_draft.as_ref()).count();
        let badge = crate::session_data::rail_chats_count(&team.id, cx);
        input.chats.count += badge.count;
    }
    drop(chats_span);
    // #EXP-2666: the Chats badge is always muted (nav-badges.json chatsBadge).
    input.chats.tone = IdeTone::Muted;
    let needs_you = {
        let _span = tracing::trace_span!("rail.needs_you").entered();
        crate::needs_you::counts(cx)
    };
    input.needs_you = needs_you.total;
    // #PERF-19: what needs the app mutably first (the team marks' images,
    // the live roots' memo); the rest reads the store BY REFERENCE (was a
    // clone of every root session and every PR per derive).
    let images: HashMap<String, Option<crate::markdown::CachedImage>> =
        shown.iter().filter_map(|id| all_teams.iter().find(|t| &t.id == id)).map(|team| (team.id.clone(), crate::user_avatar::team_image(team.icon_url.as_deref(), cx))).collect();
    let live_roots: Vec<(String, Vec<crate::session_data::LiveRootRow>)> = {
        let _span = tracing::trace_span!("rail.live_roots").entered();
        all_teams.iter().map(|team| (team.id.clone(), crate::session_data::live_roots_for_rail(&team.id, cx))).collect()
    };
    let cx: &App = cx;
    let session_rows = collections.sessions.read(cx);
    let sessions: Vec<&domain::rows::SessionRow> = session_rows.iter().filter(|s| s.parent_id.is_none()).collect();
    // ONE pass for every team (was per team, and every placed session's tree
    // walked all synced sessions: O(placed × sessions) per refresh).
    let session_inputs: Vec<domain::sidebar_tree::SidebarSessionInput> =
        sessions.iter().filter_map(|s| Some(domain::sidebar_tree::SidebarSessionInput { id: s.id.clone(), team_id: s.team_id.clone()?, parent_id: None })).collect();
    let root_by_id: HashMap<&str, &domain::rows::SessionRow> = sessions.iter().map(|s| (s.id.as_str(), *s)).collect();
    let mut trees: HashMap<&str, Vec<&str>> = HashMap::new();
    for s in session_rows.iter() {
        trees.entry(s.root_id_or_self()).or_default().push(s.id.as_str());
    }
    let pull_rows = collections.pull_requests.read(cx);
    let all_pulls: Vec<&domain::rows::PullRequestRow> = pull_rows.iter().collect();
    // #PERF-19: each repository's checks rollup, kept per PRs write (each
    // derive re-read every PR of every repository).
    let rollups: Rc<HashMap<String, Option<&'static str>>> = {
        type Memo = Option<((gpui::EntityId, u64), Rc<HashMap<String, Option<&'static str>>>)>;
        thread_local! {
            static MEMO: RefCell<Memo> = const { RefCell::new(None) };
        }
        let stamp = (collections.pull_requests.entity_id(), pull_rows.revision());
        MEMO.with(|memo| {
            if let Some((at, rollups)) = memo.borrow().as_ref().filter(|(at, _)| *at == stamp) {
                let _ = at;
                return rollups.clone();
            }
            let mut pulls_by_repo: HashMap<&str, Vec<&domain::rows::PullRequestRow>> = HashMap::new();
            for pull in all_pulls.iter().copied() {
                if let Some(repo) = pull.repository_id.as_deref() {
                    pulls_by_repo.entry(repo).or_default().push(pull);
                }
            }
            let rollups: Rc<HashMap<String, Option<&'static str>>> = Rc::new(
                pulls_by_repo
                    .iter()
                    .map(|(repo, pulls)| {
                        let prs: Vec<domain::repo_page::RepoPr> = pulls.iter().map(|pull| domain::repo_page::RepoPr::from_row(pull)).collect();
                        (repo.to_string(), domain::repo_page::repo_checks_rollup(&prs))
                    })
                    .collect(),
            );
            *memo.borrow_mut() = Some((stamp, rollups.clone()));
            rollups
        })
    };
    let teams_span = tracing::trace_span!("rail.teams").entered();
    for team_id in &shown {
        let Some(team) = all_teams.iter().find(|t| &t.id == team_id) else { continue };
        let mark = team_mark_icon(team_id);
        let image = images.get(team_id).cloned().flatten();
        glyphs.insert(mark.clone(), Glyph::Team(team_id.clone(), image.is_some()));
        marks.insert(team_id.clone(), image);
        let mut items = Vec::new();
        for board in collections.boards_in_team(team_id, cx) {
            let icon = format!("ide:board:{}", board.id);
            items.push(IdeItemInput { kind: "board".into(), id: board.id.clone(), name: board.name.clone(), icon: icon.clone(), ..Default::default() });
            glyphs.insert(icon, Glyph::Board(board));
        }
        // #EXP-2171: the team's repositories, after its boards; the trailing
        // side = the checks rollup of its live PRs, else GitHub's mark.
        for repo in collections.repositories_in_team(team_id, cx) {
            let checks = rollups.get(repo.id.as_str()).copied().flatten().and_then(|state| serde_json::from_value(json!(state)).ok());
            extras.repositories.insert(repo.id.clone(), domain::sidebar_tree::sidebar_repository_trailing(repo.provider(), checks));
            let name = domain::sidebar_tree::repository_name(&repo.full_name).to_string();
            items.push(IdeItemInput { kind: "repository".into(), id: repo.id.clone(), name, icon: domain::sidebar_tree::SIDEBAR_REPOSITORY_GLYPH.into(), ..Default::default() });
        }
        // #EXP-2666: the Teams tree never badges (nav-badges.json).
        for agent in tracing::trace_span!("rail.agents").in_scope(|| crate::session_data::rail_agents_in_team(team_id, cx)) {
            let icon = format!("ide:agent:{}", agent.agent_id);
            items.push(IdeItemInput { kind: "agent".into(), id: agent.agent_id.clone(), name: agent.name.clone(), icon: icon.clone(), ..Default::default() });
            glyphs.insert(icon, Glyph::Agent(agent));
        }
        for app in crate::apps_view::app_entries(team_id, cx) {
            let icon = format!("ide:app:{}", app.id);
            items.push(IdeItemInput { kind: "app".into(), id: app.id.clone(), slug: Some(app.slug.clone()), name: app.name.clone(), icon: icon.clone(), ..Default::default() });
            glyphs.insert(icon, Glyph::App(app));
        }
        let _placed_span = tracing::trace_span!("rail.placed").entered();
        let entries = layout_entries(team_id, cx);
        // #EXP-2027: the team's root sessions the member placed, in entry
        // order (sidebarTeamItems), ended ones too until removed.
        let placed = domain::sidebar_tree::sidebar_team_items(
            team_id,
            &[],
            &[],
            &[],
            &[],
            &session_inputs,
            &entries,
        );
        for item in placed {
            let Some(session) = root_by_id.get(item.id.as_str()).copied() else { continue };
            let icon = format!("ide:run:{}", session.id);
            let agent = crate::run_rows::run_agent(session.cli.as_deref());
            let state = crate::sidebar::running_row_state(crate::session_data::session_is_working(session), false);
            glyphs.insert(icon.clone(), Glyph::Run(agent, state));
            let tree: Vec<String> = trees.get(session.id.as_str()).into_iter().flatten().map(|id| id.to_string()).collect();
            let name = crate::session_data::session_title_of(&session.id, cx).unwrap_or_else(|| domain::session_tree::SESSION_CHAT.copy.untitled.clone());
            items.push(IdeItemInput { kind: "session".into(), id: session.id.clone(), name, icon, session_ids: tree, ..Default::default() });
        }
        input.closed.extend(entries.iter().filter(|e| e.kind == SidebarEntryKind::Folder && !crate::ui_prefs::sidebar_folder_open(&sidebar_folder_open_key(team_id, &e.id))).map(|e| e.id.clone()));
        input.teams.push(IdeTeamInput {
            id: team_id.clone(),
            name: team.name.clone(),
            mark,
            open: crate::ui_prefs::sidebar_folder_open(&domain::sidebar_tree::sidebar_team_open_key(team_id)),
            owner: crate::settings::is_owner(cx, team_id),
            items,
            layout: entries.into_iter().map(layout_entry).collect(),
        });
    }
    drop(teams_span);
    {
        let _span = tracing::trace_span!("rail.prs").entered();
        // #EXP-2171: a synced repository names its row (the url carries its slug).
        let names: HashMap<String, String> = collections.repositories.read(cx).iter().map(|repo| (repo.id.clone(), domain::sidebar_tree::repository_name(&repo.full_name).to_string())).collect();
        input.repos = all_teams.iter().flat_map(|team| ecode_repos(&team.id, all_pulls.iter().copied(), &names)).collect();
    }
    let _span = tracing::trace_span!("rail.active").entered();
    for (team, rows) in all_teams.iter().zip(live_roots) {
        debug_assert_eq!(team.id, rows.0);
        for row in rows.1 {
            // #PERF-31: the rows by reference (a clone per tree member
            // copied every digest).
            let agent = row
                .session_ids
                .iter()
                .rev()
                .filter_map(|id| session_rows.get(id))
                .find(|session| crate::session_data::session_is_working(session))
                .or_else(|| session_rows.get(&row.root_id))
                .and_then(|session| crate::run_rows::run_agent(session.cli.as_deref()));
            let icon = format!("ide:run:{}", row.root_id);
            glyphs.insert(icon.clone(), Glyph::Run(agent, crate::sidebar::running_row_state(row.busy, row.needs_you)));
            if let Some(device) = &row.device_id {
                glyphs.insert(format!("ide:device:{}", row.root_id), Glyph::Device { device: device.clone(), row: row.root_id.clone() });
            }
            let team_mark = shown.contains(&team.id).then(|| team_mark_icon(&team.id));
            if session_rows.get(&row.root_id).is_some_and(|root| crate::chat_actions::chat_entries_of(root, cx).contains(&domain::chats::ChatMenuEntry::Delete)) {
                extras.deletable.insert(row.root_id.clone());
            }

            input.active.push(IdeActiveInput { id: row.root_id, title: row.title, icon, session_ids: row.session_ids, team_mark, team: Some(team.id.clone()) });
        }
    }
    (input, glyphs, extras)
}

/// The fixture's output as the document binds it: counts as glyph names, the
/// active rows' device glyphs, every team row's `team`. #EXP-2685: no
/// `hover` (the rows reveal their controls themselves, `revealTrailing`).
fn shaped(input: &IdeSidebarInput, glyphs: &HashMap<String, Glyph>, extras: &RowExtras) -> Value {
    let mut value = serde_json::to_value(ide_sidebar(input)).expect("the sidebar serializes");
    let mark = |rows: &mut Value| {
        for row in rows.as_array_mut().into_iter().flatten() {
            row["dotIcon"] = count_icon(row["count"].as_str(), row["tone"].as_str().unwrap_or("muted"));
        }
    };
    mark(&mut value["nav"]);
    mark(&mut value["devices"]);
    mark(&mut value["ci"]);
    // #EXP-2124: the Assistant wears the brand mark in its disc.
    for row in value["nav"].as_array_mut().into_iter().flatten().filter(|row| row["id"] == "assistant") {
        row["icon"] = json!(ASSISTANT_MARK);
    }
    // #EXP-2124: a device row's menu (Rename on the viewer's own: no team
    // mark) and its name in place.
    for row in value["devices"].as_array_mut().into_iter().flatten().filter(|row| row["kind"] == "device") {
        let mine = input.devices.iter().any(|d| d.id == row["id"].as_str().unwrap_or_default() && d.team_mark.is_none());
        row["menu"] = json!(if mine { "device-mine" } else { "device-other" });
        row["editing"] = json!(extras.editing_device.as_deref() == row["id"].as_str());
        // #EXP-2369: a cloud device by its state: not muted, its badge.
        let cloud = cloud_state_mark(row["id"].as_str().unwrap_or_default());
        if glyphs.contains_key(&cloud) {
            row["muted"] = json!(false);
            row["mark"] = json!(cloud);
        }
    }
    for team in value["teams"].as_array_mut().into_iter().flatten() {
        let id = team["id"].clone();
        let owner = input.teams.iter().find(|t| t.id == id.as_str().unwrap_or_default()).is_some_and(|t| t.owner);
        mark(&mut team["rows"]);
        let folders: Vec<(String, String)> = team["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| row["kind"] == "folder")
            .map(|row| (row["id"].as_str().unwrap_or_default().to_string(), row["title"].as_str().unwrap_or_default().to_string()))
            .collect();
        // The folder the rows that follow sit in (depth 2 under it).
        let mut folder: Option<String> = None;
        for row in team["rows"].as_array_mut().into_iter().flatten() {
            row["team"] = id.clone();
            // #EXP-2109: which New list a team row's hover + opens.
            if row["kind"] == "team" {
                row["owner"] = json!(owner);
            }
            if row["kind"] == "folder" {
                folder = row["id"].as_str().map(str::to_string);
            }
            if row["kind"] != "item" {
                continue;
            }
            let inside = (row["depth"] == 2).then(|| folder.clone()).flatten();
            row["menu"] = json!(item_menu_variant(row["item"].as_str().unwrap_or_default(), owner));
            if row["item"] == "repository" {
                let trailing = row["id"].as_str().and_then(|id| extras.repositories.get(id).copied()).flatten();
                let state = trailing.and_then(|t| t.state).map(|state| serde_json::to_value(state).unwrap_or_default());
                let label = state.as_ref().and_then(Value::as_str).and_then(|state| domain::repo_page::REPO_PAGE.copy.checks.of(state)).map(|chip| chip.label.clone());
                row["checks"] = state.unwrap_or(Value::Null);
                row["checksLabel"] = json!(label.unwrap_or_default());
                row["trailing"] = json!(trailing.map(|t| serde_json::to_value(t.kind).unwrap_or_default()));
            }
            row["moveItems"] = Value::Array(move_items(&folders, inside.as_deref()));
        }
    }
    value["computer"] = json!("ide:computer");
    value["signedIn"] = json!(true);
    // THE TEAM MARK ON A ROW (nav-badges.json): on the glyph.
    for list in ["devices", "active"] {
        for row in value[list].as_array_mut().into_iter().flatten() {
            if let Some(mark) = row["teamMark"].as_str().map(str::to_string) {
                row["icon"] = json!(format!("{TEAM_MARKED}{}|{mark}|{}", row["id"].as_str().unwrap_or_default(), row["icon"].as_str().unwrap_or_default()));
            }
        }
    }
    for row in value["active"].as_array_mut().into_iter().flatten() {
        let device = format!("ide:device:{}", row["id"].as_str().unwrap_or_default());
        row["deviceIcon"] = if glyphs.contains_key(&device) { json!(device) } else { Value::Null };
    }
    value["tree"] = Value::Array(tree_rows(input, &value, extras));
    value["gettingStarted"] = json!(extras.getting_started);
    value
}

/// #EXP-2555: the `selected` flags of `shown` (a [`shaped`] document) that
/// `sidebar` (the fixture's rows for a new screen) flips, as pointers into
/// `shown`; `None` when the rows differ by more than their flags (a row
/// came, went or moved, or a Pull requests row's flag flipped: that tree is
/// built into the document, not bound).
fn selection_flips(shown: &Value, sidebar: &uicore_model::ide::IdeSidebar) -> Option<Vec<(String, bool)>> {
    fn list<'a>(shown: &Value, path: &str, rows: impl ExactSizeIterator<Item = (&'a str, bool)>, out: &mut Vec<(String, bool)>) -> Option<()> {
        let have = shown.pointer(path)?.as_array()?;
        if have.len() != rows.len() {
            return None;
        }
        for (ix, (row, (id, selected))) in have.iter().zip(rows).enumerate() {
            if row["id"].as_str() != Some(id) {
                return None;
            }
            // A row without the flag (the Active label) is not selected.
            if row["selected"].as_bool().unwrap_or(false) != selected {
                out.push((format!("{path}/{ix}/selected"), selected));
            }
        }
        Some(())
    }
    let mut out = Vec::new();
    list(shown, "/nav", sidebar.nav.iter().map(|r| (r.id.as_str(), r.selected)), &mut out)?;
    list(shown, "/devices", sidebar.devices.iter().map(|r| (r.id.as_str(), r.selected)), &mut out)?;
    list(shown, "/ci", sidebar.ci.iter().map(|r| (r.id.as_str(), r.selected)), &mut out)?;
    let teams = shown["teams"].as_array()?;
    if teams.len() != sidebar.teams.len() {
        return None;
    }
    // The tree's rows: every team's rows, then (with any) the Active label
    // and the Active rows (`tree_rows`).
    let mut tree = Vec::new();
    for (ix, team) in sidebar.teams.iter().enumerate() {
        list(shown, &format!("/teams/{ix}/rows"), team.rows.iter().map(|r| (r.id.as_str(), r.selected)), &mut out)?;
        tree.extend(team.rows.iter().map(|r| (r.id.clone(), r.selected)));
    }
    list(shown, "/active", sidebar.active.iter().map(|r| (r.id.as_str(), r.selected)), &mut out)?;
    if !sidebar.active.is_empty() {
        tree.push(("active".to_string(), false));
        tree.extend(sidebar.active.iter().map(|r| (format!("{ACTIVE_KEY}{}", r.id), r.selected)));
    }
    list(shown, "/tree", tree.iter().map(|(id, selected)| (id.as_str(), *selected)), &mut out)?;
    // The Pull requests rows are host-built nodes: any flip there rebuilds them.
    let prs = shown["prs"].as_array()?;
    if prs.len() != sidebar.prs.len() || prs.iter().zip(&sidebar.prs).any(|(row, pr)| row["id"].as_str() != Some(pr.id.as_str()) || row["selected"].as_bool().unwrap_or(false) != pr.selected) {
        return None;
    }
    Some(out)
}

/// A glyph wearing a team's mark: `ide:marked:<row>|<team mark>|<glyph>`.
const TEAM_MARKED: &str = "ide:marked:";

/// #EXP-2124: the Assistant row's glyph (the IDE paints the brand mark,
/// web `AssistantMark`).
const ASSISTANT_MARK: &str = "ide:assistant";

/// #EXP-2124: which of the document's item menus a row opens (the table
/// rows that depend on the viewer: a board's and an agent's Settings, a
/// board's Archive are the owners').
fn item_menu_variant(item: &str, owner: bool) -> &'static str {
    match (item, owner) {
        ("board", true) => "board-owner",
        ("board", false) => "board",
        ("agent", true) => "agent-owner",
        ("agent", false) => "agent",
        ("app", _) => "app",
        ("repository", _) => "repository",
        _ => "session",
    }
}

/// #EXP-2124 `move`: Move to folder's rows: the team's folders (but the one
/// the item sits in), then New folder, then Top level for an item in a
/// folder.
fn move_items(folders: &[(String, String)], inside: Option<&str>) -> Vec<Value> {
    use domain::sidebar_menus::{sidebar_menu_copy, sidebar_menu_icon};
    let mut rows: Vec<Value> = folders
        .iter()
        .filter(|(id, _)| Some(id.as_str()) != inside)
        .map(|(id, name)| json!({"label": name, "value": format!("{MOVE_FOLDER}{id}"), "icon": "ui-folder"}))
        .collect();
    if !rows.is_empty() {
        rows.push(json!({"kind": "separator"}));
    }
    rows.push(json!({"label": sidebar_menu_copy("new-folder"), "value": "new-folder", "icon": sidebar_menu_icon("new-folder")}));
    if inside.is_some() {
        rows.push(json!({"label": sidebar_menu_copy("top-level"), "value": "top-level"}));
    }
    rows
}

/// A Move to folder row's value for a folder: `folder:<id>`.
const MOVE_FOLDER: &str = "folder:";

/// The key an Active row takes in the tree's List (a placed session's own
/// row keeps the bare id).
const ACTIVE_KEY: &str = "active:";

/// #EXP-2027: the teams and the Active band as ONE List's rows (so an
/// Active row drags into a team): every team's rows, then the Active label
/// row and one row per running chat (key `active:<root>`, depth 1, its
/// team).
fn tree_rows(input: &IdeSidebarInput, value: &Value, extras: &RowExtras) -> Vec<Value> {
    let mut rows: Vec<Value> = value["teams"].as_array().into_iter().flatten().flat_map(|team| team["rows"].as_array().cloned().unwrap_or_default()).collect();
    let active = value["active"].as_array().cloned().unwrap_or_default();
    if !active.is_empty() {
        rows.push(json!({"kind": "active-head", "id": "active", "depth": 0, "group": true, "open": true, "title": "Active"}));
        for (row, source) in active.into_iter().zip(&input.active) {
            let key = format!("{ACTIVE_KEY}{}", source.id);
            let mut row = row;
            row["kind"] = json!("active");
            row["session"] = json!(source.id);
            row["id"] = json!(key);
            row["depth"] = json!(1);
            row["group"] = json!(false);
            row["team"] = json!(source.team.clone());
            let menu = if extras.deletable.contains(&source.id) { "active-delete" } else { "active" };
            // #EXP-2124: a chat already in its team's list has no Add to sidebar.
            let placed = input.teams.iter().any(|team| team.items.iter().any(|item| item.kind == "session" && item.id == source.id));
            row["menu"] = json!(if placed { format!("{menu}-placed") } else { menu.to_string() });
            rows.push(row);
        }
    }
    rows
}

/// #EXP-1616: the Pull requests tree's rows as nodes. A Row's `depth`
/// never binds (the tree guides are computed against its siblings), so the
/// host writes them into the document's `List{divided: false}` itself (the
/// other sidebar sections' list: no dividers; `depth` indents).
fn pr_tree_rows(prs: &Value) -> Vec<Value> {
    prs.as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(ix, row)| {
            let mut props = json!({"title": row["title"], "depth": row["depth"], "density": "compact", "pressable": true, "selected": row["selected"]});
            for key in ["identifier", "subtitle", "icon"] {
                if !row[key].is_null() {
                    props[key] = row[key].clone();
                }
            }
            json!({"id": format!("ide_pr_{ix}"), "component": "Row", "props": props, "on": {"press": {"event": {"name": "ide_open", "context": {"kind": "repo", "id": row["repo"]}}}}})
        })
        .collect()
}

/// The document with `prs` as the `ide_prs_tree` List's rows.
fn with_pr_tree(doc: &uicore_gpui::inline::Document, prs: &Value) -> Option<eui_core::types::NestedNode> {
    fn fill(node: &mut Value, rows: &[Value]) -> bool {
        if node["id"] == "ide_prs_tree" {
            node["children"] = Value::Array(rows.to_vec());
            return true;
        }
        node["children"].as_array_mut().into_iter().flatten().any(|child| fill(child, rows))
            || node["slots"].as_object_mut().into_iter().flat_map(|slots| slots.values_mut()).any(|slot| fill(slot, rows))
    }
    let mut root = uicore_gpui::inline::root_json(doc)?;
    fill(&mut root, &pr_tree_rows(prs)).then(|| serde_json::from_value(root).ok()).flatten()
}

/// The ids of the document's row templates (`ide_board_row`, …): a row's
/// instance is `<template>.<key>`.
fn row_templates(node: &Value, out: &mut Vec<String>) {
    if let Some(id) = node["id"].as_str().filter(|id| id.ends_with("_row")) {
        out.push(id.to_string());
    }
    for child in node["children"].as_array().into_iter().flatten().chain(node["slots"].as_object().into_iter().flat_map(|slots| slots.values())) {
        row_templates(child, out);
    }
}

/// The sidebar document in the window: one per [`crate::sidebar::RailView`].
pub(crate) struct SidebarRegion {
    view: Entity<SurfaceView>,
    /// The corner's own mount (the footer, [`CORNER`]).
    footer: Entity<SurfaceView>,
    /// The footer's account.
    me: Rc<RefCell<Option<AccountFace>>>,
    footer_shown: Option<Value>,
    team_marks: Rc<RefCell<TeamMarks>>,
    /// The mounted document, for the Pull requests tree's rows.
    doc: uicore_gpui::inline::Document,
    /// The `prs` the document's tree holds.
    prs_built: Value,
    /// #PERF-31: a push from the rail's render (no notify: the frame shows it).
    in_render: bool,
    glyphs: Rc<RefCell<HashMap<String, Glyph>>>,
    pub(crate) input: IdeSidebarInput,
    /// #EXP-2124: what the row menus read beside the projection.
    extras: RowExtras,
    /// The last [`Self::refresh`] ran on an issue draft's screen.
    draft_open: bool,
    shown: Option<Value>,
    /// #EXP-1741: the Computer button's state (the corner paints it).
    computer: Rc<RefCell<Option<crate::sidebar::ComputerState>>>,
    /// The Computer button changed since the document last repainted.
    computer_changed: bool,
    /// #EXP-1832: the folder whose name is an Input in place, and whether
    /// that Input still waits for the focus.
    editing: Rc<RefCell<Option<String>>>,
    focus_pending: bool,
    /// The dev team-menu capture opened its menu ([`Self::dev_open_team_menu`]).
    dev_team_menu_done: bool,
    /// The dev sidebar-scroll capture wheeled its rows ([`Self::dev_scroll_rows`]).
    dev_scroll_done: bool,
    /// The row kind the dev row-menu capture right-clicked last ([`Self::dev_open_row_menu`]).
    dev_row_menu_done: Option<String>,
    /// #EXP-2027: the Chats row whose drag the tree's List shows.
    chat_drag: Option<String>,
    window: AnyWindowHandle,
    /// The pictures show a sample, not the store.
    #[cfg(test)]
    frozen: bool,
    /// #EXP-2685 (tests): how often the rows' data was written.
    #[cfg(test)]
    pub(crate) data_writes: usize,
}

impl SidebarRegion {
    /// #EXP-2109: a row's Move to folder rows, as its sidebar menu shows them.
    fn move_items_of(&self, id: &str) -> Vec<Value> {
        let rows = self.shown.as_ref().and_then(|value| value["tree"].as_array());
        let own = rows.into_iter().flatten().find(|row| row["id"] == id && row["kind"] == "item").and_then(|row| row["moveItems"].as_array().cloned());
        own.unwrap_or_else(|| move_items(&[], None))
    }

    pub(crate) fn new(nav: Entity<Navigation>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let region = Self::build(nav, window, cx);
        cx.default_global::<SidebarRegions>().0.insert(window.window_handle().window_id(), region.downgrade());
        region
    }

    fn build(nav: Entity<Navigation>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx: &mut gpui::Context<Self>| {
            let glyphs = Rc::new(RefCell::new(HashMap::new()));
            let computer = Rc::new(RefCell::new(None));
            let editing = Rc::new(RefCell::new(None));
            let me = Rc::new(RefCell::new(None));
            let team_marks = Rc::new(RefCell::new(TeamMarks::new()));
            let host = Rc::new(RegionHost { team_marks: team_marks.clone(), computer: computer.clone(), me: me.clone(), glyphs: glyphs.clone(), editing: editing.clone(), window: window.window_handle(), region: cx.weak_entity(), nav });
            let source = uicore_gpui::inline::document(uicore_docs::doc("sidebar").expect("the factory sidebar"));
            let mut doc = source.clone();
            with_table_menus(&mut doc);
            uicore_gpui::inline::without(&mut doc, PRUNED);
            uicore_gpui::inline::without(&mut doc, &[CORNER]);
            // #EXP-1741: the IDE's sidebar never folds (eDE's is the rail).
            uicore_gpui::inline::set_prop(&mut doc, "sidebar", "collapsed", json!(false));
            // #EDE-281: the rows' scroll runs to the rail's right edge, so its
            // bar sits on the sidebar's border as on the web; the rows keep
            // their inset inside it (the column fills the rail less the
            // root's left inset, the default theme's `xs`).
            uicore_gpui::inline::set_style(&mut doc, "root", "paddingRight", json!(0));
            let rail = crate::resize_edge::SidebarPanel::Main.default_width();
            uicore_gpui::inline::set_prop(&mut doc, "sidebar", "width", json!(rail - 4.));
            for id in ["sections", GETTING_STARTED] {
                uicore_gpui::inline::set_style(&mut doc, id, "paddingRight", json!("$spacing.xs"));
            }
            let theme = uicore_gpui::inline::theme(&eui_core::themes::default_theme());
            let view = uicore_gpui::inline::mount(&doc, &uicore_data::Feed::new(), theme.clone(), host.clone(), Mode::Dark, window, cx);
            // The footer: the corner alone, its row at the rail's bottom
            // inset (the rail pads under it).
            let mut corner = source;
            uicore_gpui::inline::without(&mut corner, FOOTER_PRUNED);
            uicore_gpui::inline::set_prop(&mut corner, "sidebar", "collapsed", json!(false));
            uicore_gpui::inline::set_style(&mut corner, "root", "paddingTop", json!(0));
            uicore_gpui::inline::set_style(&mut corner, "root", "paddingBottom", json!(0));
            uicore_gpui::inline::set_style(&mut corner, "root", "height", Value::Null);
            // #EXP-2052: the account menu is taller than the 36px row it
            // hangs from: it is placed against the window (above the row,
            // `side: top`), not the row's own box, where "below" had more
            // room and it opened off the window's bottom edge.
            let footer = uicore_gpui::inline::mount_lifted(&corner, &uicore_data::Feed::new(), theme, host, Mode::Dark, window, cx);
            Self {
                view,
                footer,
                me,
                footer_shown: None,
                team_marks,
                doc,
                prs_built: json!([]),
                in_render: false,
                glyphs,
                input: IdeSidebarInput::default(),
                extras: RowExtras::default(),
                draft_open: false,
                shown: None,
                computer,
                computer_changed: true,
                editing,
                focus_pending: false,
                dev_team_menu_done: false,
                dev_scroll_done: false,
                dev_row_menu_done: None,
                chat_drag: None,
                window: window.window_handle(),
                #[cfg(test)]
                frozen: false,
                #[cfg(test)]
                data_writes: 0,
            }
        })
    }

    /// Re-reads the rows (the rail's render: it observes what they show).
    pub(crate) fn refresh(&mut self, nav: &Entity<Navigation>, cx: &mut gpui::Context<Self>) {
        #[cfg(test)]
        if self.frozen {
            return;
        }
        let (input, glyphs, extras) = {
            let _span = tracing::trace_span!("rail.gather").entered();
            let mut marks = TeamMarks::new();
            let out = gather(nav, &mut marks, cx);
            *self.team_marks.borrow_mut() = marks;
            out
        };
        // A glyph is host-painted: its state changes without the data.
        // #PERF-31: no notify for it, nor for the rows' data: `refresh` runs
        // in the rail's render, which renders the rows' surface (and so its
        // glyphs) in this very frame; a notify now only re-rendered and
        // re-prepainted the whole rail once more on the next frame.
        *self.glyphs.borrow_mut() = glyphs;
        self.draft_open = matches!(resolved_screen(nav, cx), Some(Screen::IssueDraft { .. }));
        self.input = input;
        self.extras = RowExtras { editing_device: self.extras.editing_device.take(), ..extras };
        self.in_render = true;
        self.push(cx);
        self.in_render = false;
        self.repaint_computer(cx);
    }

    /// #EXP-2555: the window moved to another screen and nothing the rows
    /// read beside it changed (the store, the team, the account, the
    /// minute): the last gathered input with the new screen, so only the
    /// rows whose `selected` flips are written. `false` = the rows need a
    /// whole [`Self::refresh`] (an issue draft's screen also changes the
    /// Drafts count).
    pub(crate) fn select(&mut self, nav: &Entity<Navigation>, cx: &mut gpui::Context<Self>) -> bool {
        #[cfg(test)]
        if self.frozen {
            return true;
        }
        let screen = resolved_screen(nav, cx);
        if self.shown.is_none() || self.draft_open || matches!(screen, Some(Screen::IssueDraft { .. })) {
            return false;
        }
        let _span = tracing::trace_span!("rail.select").entered();
        let board = active_board_id(nav, cx);
        self.input.screen = screen_key(screen.as_ref(), board.as_deref(), cx);
        self.extras.getting_started = crate::getting_started::getting_started_visible(nav, cx);
        // #EXP-2555: only `selected` flags flipped: those leaves alone, not
        // the whole document reshaped and diffed.
        if let Some(flips) = self.flipped_rows() {
            self.write_flips(flips, cx);
            self.repaint_computer(cx);
            return true;
        }
        self.in_render = true;
        self.push(cx);
        self.in_render = false;
        self.repaint_computer(cx);
        true
    }

    /// #EXP-2555: the rows whose `selected` flag the screen just flipped, as
    /// (pointer under `/shell/ide`, flag); `None` = more than the flags
    /// moved (a row came or went, a Pull requests row lit, Getting started,
    /// a folder edit) and the rows need a whole [`Self::push`].
    fn flipped_rows(&self) -> Option<Vec<(String, bool)>> {
        if self.focus_pending || *self.editing.borrow() != self.input.editing_folder {
            return None;
        }
        let shown = self.shown.as_ref()?;
        if shown["gettingStarted"] != json!(self.extras.getting_started) {
            return None;
        }
        selection_flips(shown, &ide_sidebar(&self.input))
    }

    /// Writes [`Self::flipped_rows`] into the shown rows and the document
    /// (from the rail's render: the frame picks them up).
    fn write_flips(&mut self, flips: Vec<(String, bool)>, cx: &mut gpui::Context<Self>) {
        if flips.is_empty() {
            return;
        }
        let Some(shown) = self.shown.as_mut() else { return };
        for (pointer, on) in &flips {
            if let Some(flag) = shown.pointer_mut(pointer) {
                *flag = json!(on);
            }
        }
        #[cfg(test)]
        {
            self.data_writes += 1;
        }
        self.view.update(cx, |view, _| {
            let _span = tracing::trace_span!("rail.set_data").entered();
            let _ = view.set_data_all_in_render(flips.into_iter().map(|(pointer, on)| (format!("/shell/ide{pointer}"), json!(on))).collect());
        });
    }

    /// #LOGS-11: the rows stand; only the Computer button may have moved.
    pub(crate) fn repaint_computer(&mut self, cx: &mut gpui::Context<Self>) {
        if std::mem::take(&mut self.computer_changed) {
            self.footer.update(cx, |_, cx| cx.notify());
        }
    }

    /// The footer (the corner's mount), drawn by the rail under its Getting
    /// started entry.
    pub(crate) fn footer(&self) -> Entity<SurfaceView> {
        self.footer.clone()
    }

    /// The footer's account, from the rail's render (its avatar image lands
    /// after the row).
    pub(crate) fn set_me(&mut self, me: Option<AccountFace>, cx: &mut gpui::Context<Self>) {
        #[cfg(test)]
        if self.frozen {
            return;
        }
        if *self.me.borrow() != me {
            *self.me.borrow_mut() = me;
            self.footer.update(cx, |_, cx| cx.notify());
        }
        self.push_footer(cx);
    }

    /// The corner's data: the account's glyph and first name, the Computer
    /// button's glyph.
    fn push_footer(&mut self, cx: &mut gpui::Context<Self>) {
        let name = self.me.borrow().as_ref().map(|me| crate::user_avatar::first_name(&me.label).to_string()).unwrap_or_else(|| "Not signed in".to_string());
        let value = json!({"computer": "ide:computer", "me": "ide:me", "meName": name});
        if self.footer_shown.as_ref() == Some(&value) {
            return;
        }
        self.footer_shown = Some(value.clone());
        self.footer.update(cx, |view, cx| {
            let _ = view.set_data("/shell/rail", Some(json!(false)), cx);
            let _ = view.set_data("/shell/ide", Some(value), cx);
        });
    }

    /// A sample state, for the pictures.
    #[cfg(test)]
    pub(crate) fn show(&mut self, input: IdeSidebarInput, hover: Option<&str>, cx: &mut gpui::Context<Self>) {
        self.frozen = true;
        // A trunk that needs a person: the warning rides the Computer button.
        *self.computer.borrow_mut() = Some(crate::sidebar::ComputerState {
            files: true,
            source_control: true,
            tooltip: "Source Control: local commits".into(),
            badge: Some(crate::sidebar::RailBadge::Icon(crate::icons::registry::UI_WARNING, cx.theme().warning)),
            active: false,
        });
        *self.me.borrow_mut() = Some(AccountFace { user_id: "u1".into(), label: "Alex Carter".into(), image: None });
        self.push_footer(cx);
        self.input = input;
        self.push(cx);
        self.force_hover(hover, cx);
    }

    /// #EXP-2685: the pictures' and the dev captures' hovered row, as the
    /// pointer would make it: a forced `hover` on the row (its
    /// `revealTrailing` shows its controls), no data.
    pub(crate) fn force_hover(&mut self, key: Option<&str>, cx: &mut gpui::Context<Self>) {
        let mut rows = Vec::new();
        if let Some(root) = uicore_gpui::inline::root_json(&self.doc) {
            row_templates(&root, &mut rows);
        }
        let forced: Vec<(String, Vec<String>)> = key.map(|key| rows.iter().map(|row| (format!("{row}.{key}"), vec!["hover".to_string()])).collect()).unwrap_or_default();
        self.view.update(cx, |view, cx| {
            view.set_forced_states(forced, cx);
        });
    }

    /// #EXP-1832: the document's view (the pictures drag its rows) and a
    /// folder's name in place.
    #[cfg(test)]
    pub(crate) fn surface(&self) -> Entity<SurfaceView> {
        self.view.clone()
    }

    #[cfg(test)]
    pub(crate) fn show_editing(&mut self, id: Option<&str>, cx: &mut gpui::Context<Self>) {
        self.edit_folder(id.map(str::to_string), cx);
    }

    /// DEV-ONLY (`EXP_DEV_TEAM_MENU=1`, the `sidebar-team-menu` capture):
    /// once the first team row is drawn, its `…` opens its menu (the row
    /// hovered, then the button pressed, as a pointer would).
    fn dev_open_team_menu(&mut self, cx: &mut gpui::Context<Self>) {
        if self.dev_team_menu_done || std::env::var("EXP_DEV_TEAM_MENU").map_or(true, |v| v.trim().is_empty() || v == "0") {
            return;
        }
        let Some(team) = self.input.teams.first().map(|team| team.id.clone()) else { return };
        self.dev_team_menu_done = true;
        // `hover`: the row's buttons alone, no menu (#EXP-2109 pictures).
        if std::env::var("EXP_DEV_TEAM_MENU").is_ok_and(|v| v.trim() == "hover") {
            self.force_hover(Some(&team), cx);
            cx.notify();
            return;
        }
        // The `…` shows on the row's hover (`revealTrailing`), as under a pointer.
        self.force_hover(Some(&team), cx);
        let (view, handle) = (self.view.clone(), self.window);
        // Once the row and its `…` are laid out (a few frames; no frame
        // callback, a headless window never requests one).
        cx.spawn(async move |_, cx| {
            for _ in 0..40 {
                cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
                let pressed = handle
                    .update(cx, |_, window, cx| {
                        view.update(cx, |view, cx| {
                            let trigger = view.placed_nodes().iter().find(|n| n.trigger_for.as_deref().is_some_and(|t| t.starts_with("ide_team_more") && t.ends_with(&team))).map(|n| n.index);
                            let button = trigger.or_else(|| view.placed_nodes().iter().find(|n| n.id.starts_with("ide_team_more_button") && n.id.ends_with(&team)).map(|n| n.index));
                            button.map(|index| view.press(index, window, cx)).is_some()
                        })
                    })
                    .unwrap_or(true);
                if pressed {
                    break;
                }
            }
        })
        .detach();
    }

    /// DEV-ONLY (`EXP_DEV_SIDEBAR_SCROLL=1`, the sidebar-scroll pictures):
    /// a wheel over the rows past their end, through the window's own hit
    /// test as a pointer resting on a row would, every half second for ten
    /// seconds (the synced rows keep growing the list while they land).
    fn dev_scroll_rows(&mut self, cx: &mut gpui::Context<Self>) {
        if self.dev_scroll_done || std::env::var("EXP_DEV_SIDEBAR_SCROLL").map_or(true, |v| v.trim().is_empty() || v == "0") {
            return;
        }
        self.dev_scroll_done = true;
        let (view, handle) = (self.view.clone(), self.window);
        cx.spawn(async move |_, cx| {
            for _ in 0..20 {
                cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                let _ = handle.update(cx, |_, window, cx| {
                    let Some((origin, frame)) = view.read_with(cx, |view, _| Some((view.origin(), view.frame(view.index_of("scroll")?)?))) else { return };
                    let at = gpui::point(origin.x + gpui::px(frame.x + frame.w / 2.0), origin.y + gpui::px(frame.y + frame.h / 2.0));
                    window.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Default::default() }), cx);
                    let wheel = gpui::ScrollWheelEvent { position: at, delta: gpui::ScrollDelta::Lines(gpui::point(0., -1000.)), ..Default::default() };
                    #[allow(deprecated)]
                    window.dispatch_event(gpui::InputEvent::to_platform_input(wheel), cx);
                });
            }
        })
        .detach();
    }

    /// DEV-ONLY (`EXP_DEV_SIDEBAR_MENU=device|board`, the
    /// `sidebar-device-menu` / `sidebar-board-menu` captures, #EXP-2124): once
    /// the first row of that kind is drawn, a right-click on it opens its
    /// menu, through the window's own hit test as a pointer would.
    fn dev_open_row_menu(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(kind) = std::env::var("EXP_DEV_SIDEBAR_MENU").ok().filter(|v| !v.trim().is_empty() && v != "0") else { return };
        if self.dev_row_menu_done.as_deref() == Some(kind.as_str()) {
            return;
        }
        let rows: &[&str] = match kind.as_str() {
            "device" => &["ide_device_mine_row.", "ide_device_other_row.", "ide_device_mine_muted_row.", "ide_device_other_muted_row."],
            "board" => &["ide_board_owner_row.", "ide_board_row."],
            "agent" => &["ide_agent_owner_row.", "ide_agent_row."],
            "app" => &["ide_app_row."],
            "repository" => &["ide_repository_row.", "ide_repository_child_row."],
            _ => &["ide_team_row."],
        };
        let rows: Vec<String> = rows.iter().map(|r| r.to_string()).collect();
        self.dev_row_menu_done = Some(kind);
        let (view, handle) = (self.view.clone(), self.window);
        cx.spawn(async move |_, cx| {
            for _ in 0..80 {
                cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                let clicked = handle
                    .update(cx, |_, window, cx| {
                        let Some((origin, frame)) = view.read_with(cx, |view, _| {
                            let node = view.placed_nodes().iter().find(|n| rows.iter().any(|r| n.id.starts_with(r.as_str()))).map(|n| n.index)?;
                            Some((view.origin(), view.frame(node).filter(|f| f.w > 0. && f.h > 0.)?))
                        }) else {
                            return false;
                        };
                        let at = gpui::point(origin.x + gpui::px(frame.x + frame.w / 3.0), origin.y + gpui::px(frame.y + frame.h / 2.0));
                        window.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers: Default::default() }), cx);
                        window.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Right, position: at, modifiers: Default::default(), click_count: 1, first_mouse: false }), cx);
                        window.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Right, position: at, modifiers: Default::default(), click_count: 1 }), cx);
                        true
                    })
                    .unwrap_or(true);
                if clicked {
                    break;
                }
            }
        })
        .detach();
    }

    fn push(&mut self, cx: &mut gpui::Context<Self>) {
        self.dev_open_team_menu(cx);
        self.dev_open_row_menu(cx);
        self.dev_scroll_rows(cx);
        self.input.editing_folder = self.editing.borrow().clone();
        let value = tracing::trace_span!("rail.shaped").in_scope(|| shaped(&self.input, &self.glyphs.borrow(), &self.extras));
        if self.focus_pending {
            self.focus_editing(&value, cx);
        }

        if self.shown.as_ref() == Some(&value) {
            return;
        }
        self.shown = Some(value.clone());
        let _span = tracing::trace_span!("rail.push").entered();
        if value["prs"] != self.prs_built {
            self.prs_built = value["prs"].clone();
            if let Some(tree) = with_pr_tree(&self.doc, &self.prs_built) {
                self.view.update(cx, |view, cx| {
                    let outcome = view.set_nested(tree, cx);
                    if !outcome.issues.is_empty() {
                        tracing::warn!("the sidebar's Pull requests tree: {:?}", outcome.issues);
                    }
                });
            }
        }
        #[cfg(test)]
        {
            self.data_writes += 1;
        }
        let in_render = self.in_render;
        self.view.update(cx, |view, cx| {
            let _span = tracing::trace_span!("rail.set_data").entered();
            if in_render {
                let _ = view.set_data_in_render("/shell/rail", Some(json!(false)));
                let _ = view.set_data_in_render("/shell/ide", Some(value));
                return;
            }
            // The IDE's sidebar never folds: the nodes the rail hides read it.
            let _ = view.set_data("/shell/rail", Some(json!(false)), cx);
            let _ = view.set_data("/shell/ide", Some(value), cx);
        });
    }

    /// #EXP-1832: edit folder `id`'s name in place (a fresh folder after a
    /// drop, or Rename); `None` ends the edit.
    fn edit_folder(&mut self, id: Option<String>, cx: &mut gpui::Context<Self>) {
        self.focus_pending = id.is_some();
        *self.editing.borrow_mut() = id;
        self.push(cx);
    }

    /// #EXP-2124: edit device `id`'s name in place (Rename); `None` ends it.
    fn edit_device(&mut self, id: Option<String>, cx: &mut gpui::Context<Self>) {
        self.extras.editing_device = id.clone();
        self.push(cx);
        let Some(id) = id else { return };
        let field = format!("ide_device_name.{id}.field");
        let (view, handle) = (self.view.clone(), self.window);
        App::defer(cx, move |cx| {
            let _ = handle.update(cx, move |_, window, _| {
                window.on_next_frame(move |window, cx| {
                    view.update(cx, |view, cx| view.focus_field(&field, window, cx));
                });
            });
        });
    }

    /// #EXP-1832: focus the name Input once its row is drawn (a fresh
    /// folder's row arrives with the synced layout).
    fn focus_editing(&mut self, value: &Value, cx: &mut gpui::Context<Self>) {
        let Some(id) = self.editing.borrow().clone() else {
            self.focus_pending = false;
            return;
        };
        let drawn = value["teams"].as_array().into_iter().flatten().flat_map(|team| team["rows"].as_array().into_iter().flatten()).any(|row| row["id"] == id.as_str() && row["editing"] == true);
        if !drawn {
            return;
        }
        self.focus_pending = false;
        // The Input's text field is its `field` part.
        let field = format!("ide_folder_name.{id}.field");
        let (view, handle) = (self.view.clone(), self.window);
        // Outside this update (the rail may be mid-render): the field exists
        // once the next frame has drawn the row.
        App::defer(cx, move |cx| {
            let _ = handle.update(cx, move |_, window, _| {
                window.on_next_frame(move |window, cx| {
                    view.update(cx, |view, cx| {
                        view.focus_field(&field, window, cx);
                    });
                });
            });
        });
    }

    /// #EXP-1832: fold or unfold folder `id` on this device.
    fn toggle_folder(&mut self, team_id: &str, id: &str, cx: &mut gpui::Context<Self>) {
        let key = sidebar_folder_open_key(team_id, id);
        let open = !crate::ui_prefs::sidebar_folder_open(&key);
        crate::ui_prefs::set_sidebar_folder_open(&key, open);
        self.input.closed.retain(|closed| closed != id);
        if !open {
            self.input.closed.push(id.to_string());
        }
        self.push(cx);
    }

    /// #EXP-1741: the Computer button's state, from the rail's render.
    pub(crate) fn set_computer(&mut self, state: crate::sidebar::ComputerState) {
        #[cfg(test)]
        if self.frozen {
            return;
        }
        let state = Some(state);
        if *self.computer.borrow() != state {
            *self.computer.borrow_mut() = state;
            self.computer_changed = true;
        }
    }

    /// #EXP-2027 (sidebar-tree.json `drop`): a Chats row's drag over the
    /// window: the tree's List takes it as an outside row (key
    /// `active:<root>`, like an Active row), dropped only between its
    /// team's rows (a placed row of the same session steps aside, as on
    /// web), and draws its own drop.
    pub(crate) fn chat_drag_move(&mut self, drag: &crate::chats_view::ChatRowDrag, position: gpui::Point<gpui::Pixels>, cx: &mut gpui::Context<Self>) {
        let key = format!("{ACTIVE_KEY}{}", drag.id);
        let bounds = drag.bounds.get();
        let start = self.chat_drag.as_deref() != Some(drag.id.as_str());
        let keys = start.then(|| {
            let teams = self.shown.as_ref().and_then(|v| v["teams"].as_array().cloned()).unwrap_or_default();
            let rows = teams.into_iter().find(|team| team["id"] == drag.team_id.as_str()).and_then(|team| team["rows"].as_array().cloned()).unwrap_or_default();
            rows.iter().filter_map(|row| row["id"].as_str()).filter(|id| *id != drag.id).map(str::to_string).collect::<Vec<_>>()
        });
        let live = self.view.update(cx, |view, cx| {
            if let Some(keys) = keys {
                view.list_drag_external(TREE_LIST, &key, bounds, Some(keys), ListExternalPhase::Start, position, cx);
            }
            view.list_drag_external(TREE_LIST, &key, bounds, None, ListExternalPhase::Move, position, cx)
        });
        self.chat_drag = live.then(|| drag.id.clone());
        if live && start {
            cx.set_global(ChatDragTarget(cx.weak_entity()));
        }
    }

    /// #EXP-2027: the release anywhere drops a Chats row's drag (as on
    /// web); an Esc'd drag (no gpui drag left) drops nothing.
    pub(crate) fn chat_drag_end(&mut self, position: gpui::Point<gpui::Pixels>, dropped: bool, cx: &mut gpui::Context<Self>) {
        if self.chat_drag.take().is_none() {
            return;
        }
        let phase = if dropped { ListExternalPhase::End } else { ListExternalPhase::Cancel };
        self.view.update(cx, |view, cx| view.list_drag_external(TREE_LIST, "", Default::default(), None, phase, position, cx));
    }
}

/// #EXP-2027: the sidebar showing a Chats row's drag (Esc on the Chats
/// page drops it there: [`cancel_chat_drag`]).
struct ChatDragTarget(gpui::WeakEntity<SidebarRegion>);

impl gpui::Global for ChatDragTarget {}

/// #EXP-2027: Esc dropped a Chats row's drag: its sidebar draws no drop.
pub(crate) fn cancel_chat_drag(cx: &mut App) {
    let Some(target) = cx.try_global::<ChatDragTarget>().map(|t| t.0.clone()) else { return };
    let _ = target.update(cx, |region, cx| region.chat_drag_end(Default::default(), false, cx));
}

/// The sidebar document's tree List (teams + Active, apps/ede/ui/sidebar.express).
const TREE_LIST: &str = "ide_tree_list";

impl Render for SidebarRegion {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "SidebarRegion").entered();
        // #EXP-1832: Esc in a folder's name Input keeps the name it had.
        div()
            .size_full()
            .on_key_down(cx.listener(|region, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && region.editing.borrow().is_some() {
                    region.edit_folder(None, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && region.extras.editing_device.is_some() {
                    region.edit_device(None, cx);
                    cx.stop_propagation();
                }
            }))
            .on_drag_move::<crate::chats_view::ChatRowDrag>(cx.listener(|region, event: &gpui::DragMoveEvent<crate::chats_view::ChatRowDrag>, _, cx| {
                let drag = event.drag(cx).clone();
                region.chat_drag_move(&drag, event.event.position, cx);
            }))
            .capture_any_mouse_up(cx.listener(|region, event: &gpui::MouseUpEvent, _, cx| region.chat_drag_end(event.position, cx.has_active_drag(), cx)))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(|region, event: &gpui::MouseUpEvent, _, cx| region.chat_drag_end(event.position, cx.has_active_drag(), cx)))
            .child(uicore_gpui::inline::region(&self.view))
    }
}

struct RegionHost {
    team_marks: Rc<RefCell<TeamMarks>>,
    computer: Rc<RefCell<Option<crate::sidebar::ComputerState>>>,
    me: Rc<RefCell<Option<AccountFace>>>,
    glyphs: Rc<RefCell<HashMap<String, Glyph>>>,
    editing: Rc<RefCell<Option<String>>>,
    window: AnyWindowHandle,
    region: gpui::WeakEntity<SidebarRegion>,
    nav: Entity<Navigation>,
}

impl RegionHost {
    fn in_window(&self, cx: &mut App, f: impl FnOnce(&mut Window, &mut App) + 'static) {
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| f(window, cx));
        });
    }
}

fn open_row(kind: &str, id: String, window: &mut Window, cx: &mut App) {
    match kind {
        // #EXP-2124: the Assistant opens its chat.
        "nav" if id == "assistant" => {
            if let Some(assistant) = crate::session_data::my_assistant_anywhere(None, cx) {
                navigate(window, cx, Screen::Agent { agent_id: assistant.id });
            }
        }
        "getting-started" => crate::getting_started::open_dialog(window, cx),
        "nav" => {
            let screen = match id.as_str() {
                "home" => Screen::Home,
                "needs-you" => Screen::NeedsYou,
                "chats" => Screen::Chats,
                "ci" => Screen::Ci,
                _ => Screen::Drafts,
            };
            navigate(window, cx, screen);
        }
        // #EXP-2027: a device row opens the device's page.
        "device" => navigate(window, cx, Screen::Device { device_id: id }),
        "agent" => navigate(window, cx, Screen::Agent { agent_id: id }),
        "app" => navigate(window, cx, Screen::AppRun { app: id }),
        "board" => {
            navigation::set_active_board(window, cx, id.clone());
            navigate(window, cx, Screen::BoardIssues { board_id: id });
        }
        // #EXP-2027: a placed session opens its chat.
        "session" => navigate(window, cx, navigation::session_screen_for(&id, cx)),
        "active" => navigation::navigate_from_live_rail(window, cx, Screen::Chat { session_id: id }),
        // #EXP-1616: a Pull requests row opens its repository's page (in its
        // team's settings).
        "repo" | "repository" => open_repository(&id, None, window, cx),
        "settings" => navigation::open_settings(window, cx, None),
        _ => {}
    }
}

/// #EXP-2171: a repository's page, its own work tab (`Screen::Repository`,
/// web `/t/$teamSlug/repos/$slug`), on `tab` (`None` = Pull requests).
pub(crate) fn open_repository(id: &str, tab: Option<&str>, window: &mut Window, cx: &mut App) {
    if let Some(tab) = tab {
        crate::settings::repo_page::request_tab(id, tab, cx);
    }
    navigate(window, cx, Screen::Repository { repository_id: id.to_string() });
}

fn open_gear(kind: &str, id: String, window: &mut Window, cx: &mut App) {
    let collections = Store::global(cx).collections().clone();
    match kind {
        // #EXP-2027: an agent's or board's settings open in its team's
        // settings.
        "agent" => {
            let team = collections.agents.read(cx).get(&id).and_then(|agent| agent.team_id.clone());
            navigation::open_settings(window, cx, team);
            crate::sidebar::select_settings_section(window, cx, SettingsSection::Agent(id));
        }
        "board" => {
            let team = collections.boards.read(cx).get(&id).map(|board| board.team_id.clone());
            navigation::open_settings(window, cx, team);
            crate::sidebar::select_settings_section(window, cx, SettingsSection::Board(id));
        }
        "app" => crate::app_screen::open_app_tab(window, cx, id, domain::apps::EditorTab::Settings, false),
        "device" => navigate(window, cx, Screen::DeviceSettings { device_id: id }),
        "repository" => open_repository(&id, Some("settings"), window, cx),
        _ => {}
    }
}

/// #EXP-2027: a team menu's pick: New › Board | Agent | App open their
/// creation pages, New › Session Home with the team as its pick, New folder
/// appends a folder and names it in place, Settings the team's settings.
fn team_menu(team_id: String, value: &str, region: gpui::WeakEntity<SidebarRegion>, window: &mut Window, cx: &mut App) {
    match value {
        "board" | "agent" | "app" | "session" | "repository" => new_in_team(team_id, value, window, cx),
        "settings" => navigation::open_settings(window, cx, Some(team_id)),
        "new-folder" => {
            let entries = layout_entries(&team_id, cx);
            let writes = new_folder_writes(&entries, &uuid::Uuid::new_v4().to_string());
            let created = writes.created_folder_id.clone();
            crate::ui_prefs::set_sidebar_folder_open(&domain::sidebar_tree::sidebar_team_open_key(&team_id), true);
            save_layout(team_id, writes, cx);
            let _ = region.update(cx, |region, cx| region.edit_folder(created, cx));
        }
        _ => {}
    }
}

/// #EXP-2124: every menu node of the sidebar document and the table row
/// (sidebar-menus.json `kinds`, the viewer's input) its items are. The
/// document spells them out; the IDE writes them again from the table at
/// mount (the platform's shortcut), and a test holds the two equal.
fn menu_nodes() -> Vec<(String, &'static str, domain::sidebar_menus::SidebarMenuInput, &'static [&'static str])> {
    use domain::sidebar_menus::SidebarMenuInput as I;
    let owner = I { owner: true, ..I::default() };
    let mine = I { mine: true, ..I::default() };
    let deletes = I { can_delete: true, ..I::default() };
    let mut nodes: Vec<(String, &'static str, I)> = vec![
        ("ide_nav_assistant_menu".into(), "assistant", I::default()),
        ("ide_nav_compose_menu".into(), "home", I::default()),
        ("ide_nav_compose_menu".into(), "chats", I::default()),
        ("ide_nav_page_menu".into(), "needs-you", I::default()),
        ("ide_nav_page_menu".into(), "drafts", I::default()),
        ("ide_ci_menu".into(), "ci", I::default()),
        ("ide_devices_menu".into(), "devices", I::default()),
        ("ide_device_mine_menu".into(), "device", mine),
        ("ide_device_mine_muted_menu".into(), "device", mine),
        ("ide_device_other_menu".into(), "device", I::default()),
        ("ide_device_other_muted_menu".into(), "device", I::default()),
        ("ide_teams_head_menu".into(), "teams", I::default()),
        ("ide_team_menu".into(), "team", I::default()),
        ("ide_team_more".into(), "team", owner),
        ("ide_folder_menu".into(), "folder", I::default()),
        ("ide_active_delete_menu".into(), "active-session", deletes),
        ("ide_active_keep_menu".into(), "active-session", I::default()),
        ("ide_getting_started".into(), "getting-started", I::default()),
    ];
    for sfx in ["", "_child"] {
        for (node, kind, input) in [("board_owner", "board", owner), ("board", "board", I::default()), ("app", "app", I::default()), ("agent_owner", "agent", owner), ("agent", "agent", I::default()), ("session", "session", I::default()), ("repository", "repository", I::default())] {
            nodes.push((format!("ide_{node}{sfx}_menu"), kind, input));
        }
    }
    // An Active row already in its team's list has no Add to sidebar.
    const PLACED: &[&str] = &["add-to-sidebar"];
    const TEAM_MORE_HIDDEN: &[&str] = &["new"];
    let mut out: Vec<(String, &'static str, I, &'static [&'static str])> = nodes.into_iter().map(|(node, kind, input)| (node, kind, input, &[] as &'static [&'static str])).collect();
    // #EXP-2109 (header-actions.json `rows.team`): the + is the New list, so
    // the hover `…` is the menu without New.
    for node in out.iter_mut().filter(|node| node.0 == "ide_team_more") {
        node.3 = TEAM_MORE_HIDDEN;
    }
    out.push(("ide_active_delete_placed_menu".into(), "active-session", deletes, PLACED));
    out.push(("ide_active_keep_placed_menu".into(), "active-session", I::default(), PLACED));
    out
}

/// A table menu's genUI items: New › and Move to folder › bind the row's
/// own rows (`newItems`, `moveItems`).
fn table_menu_items(kind: &str, input: domain::sidebar_menus::SidebarMenuInput, hidden: &[&str]) -> Vec<Value> {
    domain::sidebar_menus::sidebar_menu_items(kind, input, hidden, |id| match id {
        "new" => Some(json!({"@path": "newItems"})),
        "move" => Some(json!({"@path": "moveItems"})),
        _ => None,
    })
}

/// #EXP-2124: the document's menus, written from the table.
fn with_table_menus(doc: &mut uicore_gpui::inline::Document) {
    for (node, kind, input, hidden) in menu_nodes() {
        uicore_gpui::inline::set_prop(doc, &node, "items", Value::Array(table_menu_items(kind, input, hidden)));
    }
}

/// #EXP-2124: the page a row opens (`open`, `open-new-tab`).
fn row_screen(kind: &str, id: &str, cx: &App) -> Option<Screen> {
    Some(match kind {
        "assistant" => Screen::Agent { agent_id: crate::session_data::my_assistant_anywhere(None, cx)?.id },
        "home" => Screen::Home,
        "needs-you" => Screen::NeedsYou,
        "chats" => Screen::Chats,
        "drafts" => Screen::Drafts,
        "ci" => Screen::Ci,
        "device" => Screen::Device { device_id: id.into() },
        "board" => Screen::BoardIssues { board_id: id.into() },
        "app" => Screen::AppRun { app: id.into() },
        "agent" => Screen::Agent { agent_id: id.into() },
        "session" => navigation::session_screen_for(id, cx),
        "active-session" => Screen::Chat { session_id: id.into() },
        // #EXP-2171: a repository's page is a work tab (`tabs.pages`).
        "repository" => Screen::Repository { repository_id: id.into() },
        _ => return None,
    })
}

/// #EXP-2124 `copy-link`: the page's web URL (web's routes).
fn row_link(kind: &str, id: &str, cx: &App) -> Option<String> {
    let base = crate::queries::active_account(cx)?.instance_url.trim_end_matches('/').to_string();
    let collections = Store::try_global(cx)?.collections().clone();
    let team_slug = |team_id: &str| collections.teams.read(cx).get(team_id).and_then(|team| team.slug.clone());
    let path = match kind {
        "device" => format!("/devices/{id}"),
        "board" => {
            let board = collections.boards.read(cx).get(id).cloned()?;
            format!("/t/{}/boards/{}", team_slug(&board.team_id)?, board.slug?)
        }
        "app" => {
            let app = collections.apps.read(cx).get(id).cloned()?;
            format!("/t/{}/apps/{}", team_slug(app.team_id.as_deref()?)?, app.slug)
        }
        "session" | "active-session" => {
            let session = crate::session_data::session(id, cx)?;
            format!("/t/{}/sessions/{id}", team_slug(session.team_id.as_deref()?)?)
        }
        _ => return None,
    };
    Some(format!("{base}{path}"))
}

/// #EXP-2124: one pick of a sidebar row's menu (sidebar-menus.json VERBS).
fn row_menu(kind: &str, id: String, team: String, value: &str, region: gpui::WeakEntity<SidebarRegion>, window: &mut Window, cx: &mut App) {
    use domain::session_screen::SESSION_SCREEN;
    match value {
        "open" => match (kind, row_screen(kind, &id, cx)) {
            ("getting-started", _) => crate::getting_started::open_dialog(window, cx),
            ("repository", _) => open_repository(&id, None, window, cx),
            ("board", _) => open_row("board", id, window, cx),
            ("active-session", _) => open_row("active", id, window, cx),
            (_, Some(screen)) => navigate(window, cx, screen),
            _ => {}
        },
        "open-new-tab" => {
            if let Some(screen) = row_screen(kind, &id, cx) {
                crate::screens::open_tab_in_background(window, cx, screen);
            }
        }
        // #EXP-2696: THE New composer, floating.
        "new-chat" => crate::composer_dialog::open_new(window, cx, navigation::ChatSeed::default()),
        // #EXP-2171: Home's composer with this repository picked
        // (coding-readiness.json `chatRepo`).
        "new-repo-chat" => {
            if let Some(repo) = Store::global(cx).collections().repository(&id, cx) {
                navigation::open_home_with_repository(window, cx, repo.team_id, repo.id);
            }
        }
        "pull-requests" => open_repository(&id, Some("pulls"), window, cx),
        "runs" => open_repository(&id, Some("runs"), window, cx),
        "copy-clone-url" => {
            if let Some(repo) = Store::global(cx).collections().repository(&id, cx) {
                let url = domain::sidebar_tree::repository_clone_url(repo.provider(), &repo.full_name);
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
                crate::toast::success(domain::sidebar_menus::sidebar_menu_copy("cloneUrlCopied"), window, cx);
            }
        }
        "compact" | "new-conversation" => {
            let sends = &SESSION_SCREEN.menu_sends;
            let text = if value == "compact" { sends.compact.clone() } else { sends.new_conversation.clone() };
            let agent_id = if kind == "assistant" { crate::session_data::my_assistant_anywhere(None, cx).map(|a| a.id) } else { Some(id.clone()) };
            if let Some(agent_id) = agent_id {
                crate::chat_actions::send_to_agent(&agent_id, &text, cx);
            }
        }
        "add-device" => crate::machines::open_add_server_dialog(window, cx),
        "new-team" => window.dispatch_action(Box::new(crate::actions::CreateTeam), cx),
        "join-team" => window.dispatch_action(Box::new(crate::actions::JoinTeam), cx),
        "new-issue" => crate::issue_draft_screen::open_new_from_rail(window, cx, id),
        // #EXP-2583: the board's Flow page.
        "flow" => navigate(window, cx, Screen::BoardFlow { board_id: id }),
        "edit" => crate::app_screen::open_app_tab(window, cx, id, domain::apps::EditorTab::Chat, false),
        "settings" => match kind {
            "assistant" => {
                navigation::open_settings(window, cx, None);
                crate::sidebar::select_settings_section(window, cx, SettingsSection::Voice);
            }
            "device" => navigate(window, cx, Screen::DeviceSettings { device_id: id }),
            kind => open_gear(kind, id, window, cx),
        },
        "rename" if kind == "device" => {
            let _ = region.update(cx, |region, cx| region.edit_device(Some(id), cx));
        }
        "copy-link" => {
            if let Some(url) = row_link(kind, &id, cx) {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
                crate::toast::success(domain::sidebar_menus::sidebar_menu_copy("linkCopied"), window, cx);
            }
        }
        "remove-from-sidebar" => remove_from_sidebar(id, cx),
        "add-to-sidebar" => {
            let Some(row) = crate::session_data::session(&id, cx) else { return };
            let Some(team_id) = row.team_id.clone() else { return };
            let Some(input) = region.read_with(cx, |region, _| region.input.clone()).ok() else { return };
            let items = team_items(&team_id, &input);
            let entries = layout_entries(&team_id, cx);
            let source = domain::sidebar_tree::SidebarSessionInput { id: row.id.clone(), team_id: team_id.clone(), parent_id: row.parent_id.clone() };
            // Appended to its team's list (sidebar-tree.json `drop`).
            let last = domain::sidebar_folders::sidebar_tree(&items, &entries).last().map(|node| node.id().to_string());
            let mv = SidebarMove { id: row.id.clone(), before: None, after: last, into: None };
            let writes = if mv.after.is_some() {
                domain::sidebar_tree::sidebar_drop_session(&team_id, &items, &entries, &source, &mv, &uuid::Uuid::new_v4().to_string())
            } else {
                Some(append_writes(&entries, &row.id))
            };
            if let Some(writes) = writes {
                crate::ui_prefs::set_sidebar_folder_open(&domain::sidebar_tree::sidebar_team_open_key(&team_id), true);
                save_layout(team_id, writes, cx);
            }
        }
        "archive" if kind == "board" => {
            let Some(board) = Store::global(cx).collections().boards.read(cx).get(&id).cloned() else { return };
            crate::settings::board_detail::BoardDetailPane::open_archive_dialog(board.id, board.name, window, cx);
        }
        "delete" if kind == "active-session" => crate::chat_actions::confirm_delete(&id, window, cx),
        // Move to folder › a folder, New folder, Top level.
        target => {
            let target = match target.strip_prefix(MOVE_FOLDER) {
                Some(folder) => MoveTarget::Folder(folder.to_string()),
                None if target == "new-folder" && kind == "team" => {
                    return team_menu(id, "new-folder", region, window, cx);
                }
                None if target == "new-folder" => MoveTarget::NewFolder,
                None if target == "top-level" => MoveTarget::TopLevel,
                None => return,
            };
            let items = region.read_with(cx, |region, _| team_items(&team, &region.input)).unwrap_or_default();
            let entries = layout_entries(&team, cx);
            let Some(writes) = move_writes(&items, &entries, &id, &target, &uuid::Uuid::new_v4().to_string()) else { return };
            let created = writes.created_folder_id.clone();
            save_layout(team, writes, cx);
            if created.is_some() {
                let _ = region.update(cx, |region, cx| region.edit_folder(created, cx));
            }
        }
    }
}

/// #EXP-2555 (tests): window `window_id`'s rows as shown, and as a whole
/// derive (a gather) would show them now.
#[cfg(test)]
pub(crate) fn rail_rows_and_full_derive(window_id: gpui::WindowId, cx: &mut App) -> Option<(Value, Value)> {
    let region = cx.try_global::<SidebarRegions>()?.0.get(&window_id)?.upgrade()?;
    let nav = crate::navigation::nav_for_window_id(window_id, cx)?;
    let (mut input, glyphs, extras) = gather(&nav, &mut TeamMarks::new(), cx);
    let region = region.read(cx);
    input.editing_folder = region.editing.borrow().clone();
    let extras = RowExtras { editing_device: region.extras.editing_device.clone(), ..extras };
    Some((region.shown.clone()?, shaped(&input, &glyphs, &extras)))
}

/// #EXP-2109: each window's sidebar, for a header's `…` (a board's menu).
#[derive(Default)]
struct SidebarRegions(HashMap<gpui::WindowId, gpui::WeakEntity<SidebarRegion>>);

impl gpui::Global for SidebarRegions {}

/// Window `window`'s sidebar document (the shell pictures read its menus).
#[cfg(test)]
pub(crate) fn sidebar_surface(window: gpui::WindowId, cx: &App) -> Option<Entity<SurfaceView>> {
    cx.try_global::<SidebarRegions>()?.0.get(&window)?.upgrade().map(|region| region.read(cx).surface())
}

/// #EXP-2109 (header-actions.json `board`): the board header's `…`: its
/// sidebar menu without what the + does.
pub(crate) fn board_header_menu(board_id: &str, cx: &App) -> Vec<&'static str> {
    let owner = Store::try_global(cx)
        .and_then(|store| store.collections().boards.read(cx).get(board_id).map(|board| board.team_id.clone()))
        .is_some_and(|team_id| crate::settings::is_owner(cx, &team_id));
    domain::header_actions::header_menu(&domain::sidebar_menus::sidebar_item_menu("board", domain::sidebar_menus::SidebarMenuInput { owner, ..Default::default() }))
}

/// [`board_header_menu`] as THE IDE menu's rows; each pick runs the sidebar
/// row's own verb.
pub(crate) fn board_header_menu_items(
    mut menu: gpui_component::menu::PopupMenu,
    board_id: &str,
    entries: &[&'static str],
    window: &mut Window,
    cx: &mut gpui::Context<gpui_component::menu::PopupMenu>,
) -> gpui_component::menu::PopupMenu {
    use crate::icons::registry::concept_by_name;
    use domain::sidebar_menus::{sidebar_menu_copy, sidebar_menu_destructive, sidebar_menu_icon, SIDEBAR_MENU_SEPARATOR};
    let Some(team) = Store::try_global(cx).and_then(|store| store.collections().boards.read(cx).get(board_id).map(|board| board.team_id.clone())) else { return menu };
    let region = cx
        .try_global::<SidebarRegions>()
        .and_then(|regions| regions.0.get(&window.window_handle().window_id()).cloned())
        .unwrap_or_else(gpui::WeakEntity::new_invalid);
    let moves = region.read_with(cx, |region, _| region.move_items_of(board_id)).unwrap_or_default();
    let pick = |value: String| {
        let (board, team, region) = (board_id.to_string(), team.clone(), region.clone());
        move |window: &mut Window, cx: &mut App| row_menu("board", board.clone(), team.clone(), &value, region.clone(), window, cx)
    };
    for id in entries.iter().copied() {
        let icon = concept_by_name(sidebar_menu_icon(id));
        let label = sidebar_menu_copy(id);
        menu = match id {
            SIDEBAR_MENU_SEPARATOR => menu.separator(),
            "move" => {
                let rows: Vec<(Option<crate::icons::ExpIcon>, String, Option<Rc<dyn Fn(&mut Window, &mut App)>>)> = moves
                    .iter()
                    .map(|row| match row["value"].as_str() {
                        Some(value) => {
                            let run: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(pick(value.to_string()));
                            (row["icon"].as_str().and_then(concept_by_name), row["label"].as_str().unwrap_or_default().to_string(), Some(run))
                        }
                        None => (None, String::new(), None),
                    })
                    .collect();
                crate::controls::pointer_submenu(menu, icon, label, None, window, cx, move |mut sub, _, _| {
                    for (icon, label, run) in rows.iter().cloned() {
                        sub = match run {
                            Some(run) => sub.item(crate::controls::pointer_menu_item(icon, label, |_| None, move |window, cx| run(window, cx))),
                            None => sub.separator(),
                        };
                    }
                    sub
                })
            }
            id if sidebar_menu_destructive("board", id) => menu.item(crate::controls::danger_pointer_menu_item(icon.unwrap_or(crate::icons::registry::UI_DELETE), label, pick(id.to_string()))),
            id => menu.item(crate::controls::pointer_menu_item(icon, label, |_| None, pick(id.to_string()))),
        };
    }
    menu
}

/// #EXP-2124 `move`: where Move to folder puts an item.
#[derive(Debug, Clone, PartialEq)]
enum MoveTarget {
    Folder(String),
    /// A new folder holding the item, its name in edit.
    NewFolder,
    /// Out of its folder, right after it.
    TopLevel,
}

/// #EXP-2124 `move` as the team's writes; `None` = nothing to do.
fn move_writes(items: &[String], entries: &[SidebarEntry], item: &str, target: &MoveTarget, new_folder: &str) -> Option<SidebarWrites> {
    let mv = |after: Option<String>, into: Option<String>| SidebarMove { id: item.to_string(), before: None, after, into };
    match target {
        MoveTarget::Folder(folder) => sidebar_move(items, entries, &mv(None, Some(folder.clone())), new_folder),
        MoveTarget::TopLevel => {
            let parent = entries.iter().find(|e| e.kind == SidebarEntryKind::Item && e.target_id.as_deref() == Some(item))?.parent_id.clone()?;
            sidebar_move(items, entries, &mv(Some(parent), None), new_folder)
        }
        MoveTarget::NewFolder => domain::sidebar_folders::sidebar_move_to_new_folder(items, entries, item, new_folder),
    }
}

/// An item entry for `target_id` at the end of an empty team list.
fn append_writes(entries: &[SidebarEntry], target_id: &str) -> SidebarWrites {
    let last = entries.iter().filter(|e| e.parent_id.is_none()).map(|e| e.sort_order).fold(0.0_f64, f64::max);
    SidebarWrites {
        upserts: vec![domain::sidebar_folders::SidebarEntryWrite { id: None, kind: SidebarEntryKind::Item, target_id: Some(target_id.to_string()), parent_id: None, name: None, sort_order: last.floor() + 1.0 }],
        deletes: Vec::new(),
        created_folder_id: None,
    }
}

/// #EXP-2124 THE New list's verbs (the team menu's New › and the new-tab
/// menu's team submenus): Board, Agent, App open their creation pages, Chat
/// Home's composer with the team as its pick.
fn new_in_team(team_id: String, kind: &str, window: &mut Window, cx: &mut App) {
    match kind {
        "board" => navigate(window, cx, Screen::NewItem { team_id, kind: navigation::NewItemKind::Board }),
        "agent" => navigate(window, cx, Screen::NewItem { team_id, kind: navigation::NewItemKind::Agent }),
        "app" => navigate(window, cx, Screen::NewItem { team_id, kind: navigation::NewItemKind::App }),
        "repository" => navigate(window, cx, Screen::NewItem { team_id, kind: navigation::NewItemKind::Repository }),
        "session" => navigation::open_home_in_team(window, cx, team_id),
        _ => {}
    }
}

/// #EXP-2027 (sidebar-tree.json New folder): an empty folder named `New
/// folder` at the END of the team's placed nodes.
fn new_folder_writes(entries: &[SidebarEntry], id: &str) -> SidebarWrites {
    let folders: Vec<&str> = entries.iter().filter(|e| e.kind == SidebarEntryKind::Folder).map(|e| e.id.as_str()).collect();
    let last = entries
        .iter()
        .filter(|e| e.kind == SidebarEntryKind::Folder || e.parent_id.as_deref().is_none_or(|p| !folders.contains(&p)))
        .map(|e| e.sort_order)
        .fold(0.0_f64, f64::max);
    SidebarWrites {
        upserts: vec![domain::sidebar_folders::SidebarEntryWrite { id: Some(id.to_string()), kind: SidebarEntryKind::Folder, target_id: None, parent_id: None, name: Some(domain::sidebar_folders::SIDEBAR_FOLDER_DEFAULT_NAME.to_string()), sort_order: last.floor() + 1.0 }],
        deletes: Vec::new(),
        created_folder_id: Some(id.to_string()),
    }
}

/// #EXP-2027: the team a tree row belongs to: a team row's own id, an
/// item of its list, one of its folders.
fn row_team<'a>(input: &'a IdeSidebarInput, id: &str) -> Option<&'a str> {
    input.teams.iter().find(|team| team.id == id || team.items.iter().any(|item| item.id == id) || team.layout.iter().any(|entry| entry.kind == "folder" && entry.id == id)).map(|team| team.id.as_str())
}

/// #EXP-2027: one drop on the tree's List as the team and its writes; `None`
/// = refused (another team's target, an Active row onto an Active row, a
/// session of another team, a child). A drop INTO a team row lands after
/// its last top-level row.
fn tree_move(
    input: &IdeSidebarInput,
    mv: &SidebarMove,
    entries: impl Fn(&str) -> Vec<SidebarEntry>,
    session: impl Fn(&str) -> Option<domain::rows::SessionRow>,
    new_folder: &str,
) -> Option<(String, SidebarWrites)> {
    let target = mv.before.as_deref().or(mv.after.as_deref()).or(mv.into.as_deref())?;
    let team_id = row_team(input, target)?.to_string();
    let team = input.teams.iter().find(|t| t.id == team_id)?;
    let items: Vec<String> = team.items.iter().map(|i| i.id.clone()).collect();
    let entries = entries(&team_id);
    let mut mv = mv.clone();
    if mv.into.as_deref() == Some(team_id.as_str()) {
        let tree = domain::sidebar_folders::sidebar_tree(&items, &entries);
        mv.into = None;
        mv.after = Some(tree.last()?.id().to_string());
    } else if target == team_id {
        return None;
    }
    match mv.id.strip_prefix(ACTIVE_KEY) {
        Some(root) => {
            let row = session(root)?;
            mv.id = root.to_string();
            let source = domain::sidebar_tree::SidebarSessionInput { id: row.id.clone(), team_id: row.team_id.clone().unwrap_or_default(), parent_id: row.parent_id.clone() };
            Some((team_id.clone(), domain::sidebar_tree::sidebar_drop_session(&team_id, &items, &entries, &source, &mv, new_folder)?))
        }
        None => {
            if row_team(input, &mv.id)? != team_id {
                return None;
            }
            Some((team_id.clone(), sidebar_move(&items, &entries, &mv, new_folder)?))
        }
    }
}

impl HostPlugin for RegionHost {
    fn icon(&self, name: &str) -> Option<SharedString> {
        crate::exponential_ui_host::icon_path(name)
    }

    fn icon_element(&self, name: &str, size: f32, color: Hsla, cx: &App) -> Option<AnyElement> {
        if name == "ide:computer" {
            return self.computer.borrow().as_ref().map(|state| crate::sidebar::computer_button(state, cx));
        }
        // #EXP-2124: the Assistant's row: the brand mark (web `AssistantMark`).
        if name == ASSISTANT_MARK {
            return Some(assistant_mark(size, cx));
        }
        // The footer's account: the profile image or the initials on the
        // user's hue; signed out, the generic person.
        if name == "ide:me" {
            return Some(match self.me.borrow().as_ref() {
                Some(me) => crate::user_avatar::avatar_element(&me.user_id, &me.label, me.image.clone(), gpui_component::Size::Small),
                None => gpui_component::avatar::Avatar::new().with_size(gpui_component::Size::Small).into_any_element(),
            });
        }
        if let Some(state) = name.strip_prefix("ide:trunk:") {
            let badge = if state == "error" { crate::sidebar::RailBadge::Icon(crate::icons::registry::UI_ERROR, cx.theme().danger) } else { crate::sidebar::RailBadge::Icon(crate::icons::registry::UI_WARNING, cx.theme().warning) };
            return Some(crate::sidebar::rail_badge_element(badge, 12., cx));
        }
        if let Some(rest) = name.strip_prefix("ide:count:") {
            return Some(crate::sidebar::rail_badge_element(parse_count(rest)?, 12., cx));
        }
        if let Some((badge, glyph)) = name.strip_prefix("ide:badge:").and_then(|rest| rest.split_once('|')) {
            let inner = self.icon_element(glyph, size, color, cx).or_else(|| {
                let path = crate::exponential_ui_host::icon_path(glyph)?;
                Some(gpui::svg().path(path).size(gpui::px(size)).text_color(color).into_any_element())
            })?;
            let corner = crate::sidebar::rail_badge_element(parse_count(badge.strip_prefix("count:")?)?, 12., cx);
            return Some(uicore_gpui::glyphs::cornered(inner, corner, size));
        }
        if let Some((mark, glyph)) = name.strip_prefix(TEAM_MARKED).and_then(|rest| rest.split_once('|')).and_then(|(_, rest)| rest.split_once('|')) {
            let inner = self.icon_element(glyph, size, color, cx).or_else(|| {
                let path = crate::exponential_ui_host::icon_path(glyph)?;
                Some(gpui::svg().path(path).size(gpui::px(size)).text_color(color).into_any_element())
            })?;
            let team = match self.glyphs.borrow().get(mark) {
                Some(Glyph::Team(team, _)) => Some(team.clone()),
                _ => None,
            };
            let team = team.map(|team| crate::user_avatar::RowTeam {
                name: sync::Store::try_global(cx).and_then(|store| store.collections().teams.read(cx).get(&team).map(|row| row.name.clone())).unwrap_or_default().into(),
                image: self.team_marks.borrow().get(&team).cloned().flatten(),
            });
            return Some(crate::user_avatar::with_team_mark(name, inner, size, team.as_ref(), crate::user_avatar::sidebar_ground(), cx));
        }
        let glyphs = self.glyphs.borrow();
        let element = match glyphs.get(name)? {
            Glyph::Board(board) => {
                let tint = board.color.as_deref().and_then(crate::issue_header::parse_hex_color).unwrap_or_else(crate::issue_header::board_fallback_color);
                crate::icons::board_icon(board).text_color(tint).with_size(gpui::px(size)).into_any_element()
            }
            Glyph::Agent(agent) => crate::icons::agent_row_icon(agent).with_size(gpui::px(size)).into_any_element(),
            Glyph::App(app) => app.rail_icon().with_size(gpui::px(size)).into_any_element(),
            Glyph::Run(agent, state) => crate::run_rows::run_mark(*agent, *state, cx).into_any_element(),
            Glyph::Device { device, row } => crate::chats_view::chat_device_icon(Some(device), &format!("rail-{row}"), cx).unwrap_or_else(|| Icon::empty().text_color(color).into_any_element()),
            Glyph::Team(team, _) => {
                let image = self.team_marks.borrow().get(team).cloned().flatten();
                crate::user_avatar::team_avatar_of(image, size)
            }
            Glyph::Online => crate::sidebar::rail_dot(cx.theme().success).into_any_element(),
            Glyph::CloudState(badge) => crate::cloud_device::presence_badge(badge, cx).into_any_element(),
        };
        Some(element)
    }

    fn on_action(&self, event: &ActionEvent, cx: &mut App) {
        let text = |key: &str| event.context[key].as_str().unwrap_or_default().to_string();
        let (kind, id, team) = (text("kind"), text("id"), text("team"));
        let value = event.payload.as_ref().and_then(|p| p["value"].as_str()).map(str::to_string);
        let region = self.region.clone();
        match event.name.as_str() {
            "ide_open" => self.in_window(cx, move |window, cx| open_row(&kind, id, window, cx)),
            "ide_gear" => self.in_window(cx, move |window, cx| open_gear(&kind, id, window, cx)),
            // #EXP-2027: the Devices row's hover + adds a device.
            "ide_add" if kind == "device" => self.in_window(cx, crate::machines::open_add_server_dialog),
            "ide_devices" => cx.defer(move |cx| {
                let key = domain::sidebar_tree::SIDEBAR_DEVICES_OPEN_KEY;
                crate::ui_prefs::set_sidebar_folder_open(key, !crate::ui_prefs::sidebar_folder_open(key));
                let _ = region.update(cx, |region, cx| {
                    region.input.devices_open = crate::ui_prefs::sidebar_folder_open(key);
                    region.push(cx);
                });
            }),
            // #EXP-2027: a team row folds; its menu creates, adds a folder
            // or opens the team's settings.
            "ide_team" => match (text("action").as_str(), value) {
                ("fold", _) => cx.defer(move |cx| {
                    let key = domain::sidebar_tree::sidebar_team_open_key(&id);
                    let open = !crate::ui_prefs::sidebar_folder_open(&key);
                    crate::ui_prefs::set_sidebar_folder_open(&key, open);
                    let _ = region.update(cx, |region, cx| {
                        if let Some(team) = region.input.teams.iter_mut().find(|t| t.id == id) {
                            team.open = open;
                        }
                        region.push(cx);
                    });
                }),
                (_, Some(value)) => self.in_window(cx, move |window, cx| team_menu(id, &value, region, window, cx)),
                _ => {}
            },
            // The footer's account menu: web's, item for item.
            "ide_account" => {
                let action = value.unwrap_or_default();
                self.in_window(cx, move |window, cx| match action.as_str() {
                    "whats_new" => window.dispatch_action(Box::new(crate::actions::OpenWhatsNew), cx),
                    "about" => window.dispatch_action(Box::new(crate::actions::OpenAbout), cx),
                    "sign_out" => window.dispatch_action(Box::new(crate::actions::SignOut), cx),
                    _ => {}
                });
            }
            // #EXP-2124: every other row's menu (sidebar-menus.json).
            "ide_menu" => {
                let Some(value) = value else { return };
                self.in_window(cx, move |window, cx| row_menu(&kind, id, team, &value, region, window, cx));
            }
            // #EXP-2124: a device's name in place: Enter or leaving it saves
            // (`devices.rename`; a blank name keeps the old one).
            "ide_device" => {
                let action = text("action");
                cx.defer(move |cx| {
                    let Some(editing) = region.read_with(cx, |region, _| region.extras.editing_device.clone()).ok().flatten() else { return };
                    if editing != id {
                        return;
                    }
                    let field = format!("ide_device_name.{id}.field");
                    let typed = match action.as_str() {
                        "save" => value.clone(),
                        _ => region.read_with(cx, |region, cx| region.view.read(cx).field_text(&field, cx)).ok().flatten(),
                    };
                    let label = typed.unwrap_or_default().trim().to_string();
                    if !label.is_empty() {
                        if let Some(trpc) = crate::queries::trpc_client(cx) {
                            let device_id = id.clone();
                            cx.background_executor()
                                .spawn(async move {
                                    if let Err(err) = api::devices::rename(&trpc, &device_id, &label) {
                                        log::warn!("[ui] devices.rename failed: {err}");
                                    }
                                })
                                .detach();
                        }
                    }
                    let _ = region.update(cx, |region, cx| region.edit_device(None, cx));
                });
            }
            "ide_switcher" => {
                let action = value.unwrap_or_default();
                self.in_window(cx, move |window, cx| match action.as_str() {
                    "new_team" => window.dispatch_action(Box::new(crate::actions::CreateTeam), cx),
                    "join_team" => window.dispatch_action(Box::new(crate::actions::JoinTeam), cx),
                    _ => {}
                });
            }
            // #EXP-1832 / #EXP-2027: a row dropped in the tree's List: a
            // team's row moves within its team (sidebarMove), an Active row
            // dropped into a team joins it (sidebarDropSession: another
            // team's session is refused); anything across teams is refused.
            "ide_move" => {
                let Some(mv) = event.payload.as_ref().and_then(SidebarMove::from_context).or_else(|| SidebarMove::from_context(&event.context)) else { return };
                cx.defer(move |cx| {
                    let Some(input) = region.read_with(cx, |region, _| region.input.clone()).ok() else { return };
                    let Some((team, writes)) = tree_move(&input, &mv, |team| layout_entries(team, cx), |id| crate::session_data::session(id, cx), &uuid::Uuid::new_v4().to_string()) else { return };
                    let created = writes.created_folder_id.clone();
                    save_layout(team, writes, cx);
                    if created.is_some() {
                        let _ = region.update(cx, |region, cx| region.edit_folder(created, cx));
                    }
                });
            }
            // #EXP-1832: a folder row: its press folds it, its menu renames
            // or ungroups it, its name Input saves (Enter) or keeps (leaving).
            "ide_folder" => {
                let action = event.context["action"].as_str().map(str::to_string).or_else(|| value.clone()).unwrap_or_default();
                let editing = self.editing.clone();
                cx.defer(move |cx| match action.as_str() {
                    "fold" => {
                        let _ = region.update(cx, |region, cx| region.toggle_folder(&team, &id, cx));
                    }
                    "rename" => {
                        let _ = region.update(cx, |region, cx| region.edit_folder(Some(id), cx));
                    }
                    "save" => {
                        if editing.borrow().as_deref() != Some(id.as_str()) {
                            return;
                        }
                        rename_folder(id, sidebar_folder_name(value.as_deref().unwrap_or_default()), cx);
                        let _ = region.update(cx, |region, cx| region.edit_folder(None, cx));
                    }
                    // Leaving the Input saves what it holds (web's blur).
                    "leave" => {
                        if editing.borrow().as_deref() != Some(id.as_str()) {
                            return;
                        }
                        let field = format!("ide_folder_name.{id}.field");
                        let Some(value) = region.read_with(cx, |region, cx| region.view.read(cx).field_text(&field, cx)).ok().flatten() else { return };
                        rename_folder(id, sidebar_folder_name(&value), cx);
                        let _ = region.update(cx, |region, cx| region.edit_folder(None, cx));
                    }
                    "ungroup" => {
                        let Some(items) = region.read_with(cx, |region, _| team_items(&team, &region.input)).ok() else { return };
                        if let Some(writes) = sidebar_ungroup(&items, &layout_entries(&team, cx), &id) {
                            save_layout(team, writes, cx);
                        }
                    }
                    _ => {}
                });
            }
            _ => {}
        }
    }
}

/// A tab's lead (`ide:tab:<key>`) and its screen, by key.
#[derive(Default)]
struct OpenTabs {
    screens: HashMap<String, Screen>,
    leads: HashMap<String, crate::surface::RichTabStatus>,
}

fn tab_key(screen: &Screen) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&format!("{screen:?}"), &mut hasher);
    format!("{:x}", std::hash::Hasher::finish(&hasher))
}

/// The tab bar (#EXP-1726): `docs/tabbar.json` in the window, over the
/// screens panel's tabs. Terminals and work tabs are one strip; it sits on
/// top in the standalone IDE and at the bottom inside eDE
/// ([`crate::shell::tab_placement`]).
pub(crate) struct TabBarRegion {
    view: Entity<SurfaceView>,
    /// The region's painted bounds: a press right of the strip's last
    /// control falls through to the window drag behind it.
    bounds: Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    doc: uicore_gpui::inline::Document,
    tabs: Rc<RefCell<OpenTabs>>,
    hover: Rc<RefCell<Option<usize>>>,
    keys: Vec<String>,
    shown: Option<Value>,
    /// #EXP-2124: the new-tab menu's items as the document holds them, and
    /// the team marks they name.
    new_menu: Value,
    marks: Rc<RefCell<TeamMarks>>,
    /// The dev new-tab-menu capture pressed its + ([`Self::dev_open_new_menu`]).
    dev_new_menu_done: bool,
    more: Option<Vec<String>>,
    observes_panel: bool,
    _observers: Vec<gpui::Subscription>,
}

impl TabBarRegion {
    pub(crate) fn new(window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx: &mut gpui::Context<Self>| {
            let tabs = Rc::new(RefCell::new(OpenTabs::default()));
            let hover = Rc::new(RefCell::new(None));
            let marks = Rc::new(RefCell::new(TeamMarks::new()));
            let host = Rc::new(TabHost { tabs: tabs.clone(), hover: hover.clone(), marks: marks.clone(), window: window.window_handle(), region: cx.weak_entity() });
            let mut doc = uicore_gpui::inline::document(&uicore_docs::TABBAR);
            // The +N menu opens away from the window edge the strip sits on.
            let more_side = crate::shell::tab_placement().more_side;
            if more_side == uicore_model::ide::IdeEdge::Bottom {
                uicore_gpui::inline::set_prop(&mut doc, "ide_tabs_more", "side", json!("bottom"));
                uicore_gpui::inline::set_prop(&mut doc, "ide_tabs_new_menu", "side", json!("bottom"));
            }
            let theme = uicore_gpui::inline::theme(&eui_core::themes::default_theme());
            // #EXP-1814: the +N menu is taller than the 44px band: it is
            // placed against the window (below the top band, on screen).
            let view = uicore_gpui::inline::mount_lifted(&doc, &uicore_data::Feed::new(), theme, host, Mode::Dark, window, cx);
            let nav = crate::navigation::nav_for_window(window, cx);
            // #LOGS-4: the strip is a cached region now, so it observes what
            // its titles and leads read (issues, session states) itself.
            let mut observers = vec![cx.observe(&nav, |_, _, cx| cx.notify())];
            if let Some(collections) = Store::try_global(cx).map(|store| store.collections().clone()) {
                observers.push(cx.observe(&collections.issues, |_, _, cx| cx.notify()));
                // #EXP-2124: the new-tab menu lists the teams and the Assistant.
                observers.push(cx.observe(&collections.teams, |_, _, cx| cx.notify()));
                observers.push(cx.observe(&collections.agents, |_, _, cx| cx.notify()));
                // #EXP-2696: the New button's draft dot.
                observers.push(cx.observe(&collections.composer_drafts, |_, _, cx| cx.notify()));
            }
            // #EXP-2555: the rows, not the transcripts (a streaming delta
            // re-rendered the strip; no tab reads a message).
            observers.extend(crate::session_data::observe_session_rows(cx));
            Self { view, bounds: Rc::default(), doc, tabs, hover, keys: Vec::new(), shown: None, new_menu: json!([]), marks, dev_new_menu_done: false, more: None, observes_panel: false, _observers: observers }
        })
    }

    /// DEV-ONLY (`EXP_DEV_NEW_TAB_MENU=1`, the `new-tab-menu` capture,
    /// #EXP-2124): once the strip's + is laid out with its menu written, it
    /// is pressed as a pointer would.
    fn dev_open_new_menu(&mut self, window: &Window, cx: &mut gpui::Context<Self>) {
        if self.dev_new_menu_done || self.new_menu.as_array().is_none_or(|items| items.is_empty()) || std::env::var("EXP_DEV_NEW_TAB_MENU").map_or(true, |v| v.trim().is_empty() || v == "0") {
            return;
        }
        self.dev_new_menu_done = true;
        let view = self.view.clone();
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            for _ in 0..40 {
                cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                let pressed = handle
                    .update(cx, |_, window, cx| {
                        view.update(cx, |view, cx| {
                            let plus = view.index_of("ide_tabs.new").filter(|i| view.frame(*i).is_some_and(|f| f.w > 0.));
                            plus.map(|index| view.press(index, window, cx)).is_some()
                        })
                    })
                    .unwrap_or(true);
                if pressed {
                    break;
                }
            }
        })
        .detach();
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(panel) = crate::screens::screens_for_window(window, cx) else { return };
        if !self.observes_panel {
            self.observes_panel = true;
            self._observers.push(cx.observe(&panel, |_, _, cx| cx.notify()));
        }
        let items = panel.read(cx).tab_items(cx);
        let nav = crate::navigation::nav_for_window(window, cx);
        let active = resolved_screen(&nav, cx);
        let mut open = OpenTabs::default();
        let inputs: Vec<IdeTabInput> = items
            .into_iter()
            .map(|item| {
                let key = tab_key(&item.screen);
                open.screens.insert(key.clone(), item.screen);
                open.leads.insert(key.clone(), item.status);
                IdeTabInput { icon: format!("ide:tab:{key}"), key, title: item.title }
            })
            .collect();
        self.keys = inputs.iter().map(|t| t.key.clone()).collect();
        *self.tabs.borrow_mut() = open;
        let active = active.as_ref().map(tab_key);
        let projected = uicore_model::ide::ide_tabs(&inputs, active.as_deref());
        let more: Vec<Value> = self.more.iter().flatten().filter_map(|key| projected.tabs.iter().find(|t| &t.value == key)).map(|t| json!(t)).collect();
        let mut value = serde_json::to_value(&projected).expect("the tabs serialize");
        value["more"] = Value::Array(more);
        value["moreOpen"] = json!(self.more.is_some());
        // #EXP-2124: THE new-tab menu, rewritten when what it lists moved.
        let new_menu = Value::Array(self.gather_new_menu(cx));
        if new_menu != self.new_menu {
            self.new_menu = new_menu.clone();
            uicore_gpui::inline::set_prop(&mut self.doc, "ide_tabs_new_menu", "items", new_menu);
            uicore_gpui::inline::reload(&self.view, &self.doc, cx);
        }
        self.dev_open_new_menu(window, cx);
        if self.shown.as_ref() != Some(&value) {
            let tabs_changed = self.shown.as_ref().map(|s| &s["tabs"]) != Some(&value["tabs"]);
            self.shown = Some(value.clone());
            self.apply(&value, tabs_changed, cx);
        }
        // A lead is host-painted: its state changes without the data. No
        // notify (#LOGS-4): the strip renders only when what it observes
        // changed, and its document renders with it in that same frame; a
        // notify from here would dirty the cached band for the NEXT frame,
        // every frame.
    }

    fn apply(&mut self, value: &Value, tabs_changed: bool, cx: &mut gpui::Context<Self>) {
        if tabs_changed {
            uicore_gpui::inline::set_prop(&mut self.doc, "ide_tabs", "tabs", value["tabs"].clone());
            uicore_gpui::inline::reload(&self.view, &self.doc, cx);
        }
        self.view.update(cx, |view, cx| {
            for (key, value) in value.as_object().expect("an object") {
                if key != "tabs" {
                    let _ = view.set_data(&format!("/shell/ide/{key}"), Some(value.clone()), cx);
                }
            }
        });
    }

    /// #EXP-2124: the new-tab menu for the viewer (their Assistant, their
    /// teams in sidebar order), the team marks loaded on the way.
    fn gather_new_menu(&mut self, cx: &mut gpui::Context<Self>) -> Vec<Value> {
        let assistant = crate::session_data::my_assistant_anywhere(None, cx).map(|a| crate::agent_screen::agent_def_name(&a));
        let Some(store) = Store::try_global(cx) else { return Vec::new() };
        let all = store.collections().teams_sorted(cx);
        let order = domain::sidebar_tree::sidebar_teams(&all.iter().map(|t| domain::sidebar_tree::SidebarTeamInput { id: t.id.clone(), name: t.name.clone(), kind: "team".into() }).collect::<Vec<_>>());
        let mut marks = TeamMarks::new();
        let teams: Vec<NewTabTeamRow> = order
            .into_iter()
            .filter_map(|id| {
                let team = all.iter().find(|t| t.id == id)?;
                marks.insert(id.clone(), crate::user_avatar::team_image(team.icon_url.as_deref(), cx));
                Some(NewTabTeamRow { owner: crate::settings::is_owner(cx, &id), name: team.name.clone(), id })
            })
            .collect();
        *self.marks.borrow_mut() = marks;
        new_tab_menu_items(assistant.as_deref(), &teams)
    }

    /// The new-tab menu open on a sample, for the pictures.
    #[cfg(test)]
    pub(crate) fn show_new_menu(&mut self, assistant: Option<&str>, teams: &[(&str, &str, bool)], cx: &mut gpui::Context<Self>) {
        let teams: Vec<NewTabTeamRow> = teams.iter().map(|(id, name, owner)| NewTabTeamRow { id: id.to_string(), name: name.to_string(), owner: *owner }).collect();
        self.new_menu = Value::Array(new_tab_menu_items(assistant, &teams));
        uicore_gpui::inline::set_prop(&mut self.doc, "ide_tabs_new_menu", "items", self.new_menu.clone());
        uicore_gpui::inline::reload(&self.view, &self.doc, cx);
    }

    /// A sample strip, for the pictures.
    #[cfg(test)]
    pub(crate) fn show(&mut self, titles: &[&str], cx: &mut gpui::Context<Self>) {
        let inputs: Vec<IdeTabInput> = titles.iter().enumerate().map(|(i, title)| IdeTabInput { key: format!("t{i}"), title: title.to_string(), icon: "nav-chats".into() }).collect();
        let value = serde_json::to_value(uicore_model::ide::ide_tabs(&inputs, Some("t1"))).unwrap();
        self.apply(&value, true, cx);
    }

    /// The sample strip's +N menu open on its `count` last tabs, as the
    /// host's `more` answer writes it.
    #[cfg(test)]
    pub(crate) fn show_more(&mut self, titles: &[&str], count: usize, cx: &mut gpui::Context<Self>) {
        let inputs: Vec<IdeTabInput> = titles.iter().enumerate().map(|(i, title)| IdeTabInput { key: format!("t{i}"), title: title.to_string(), icon: "nav-chats".into() }).collect();
        let mut value = serde_json::to_value(uicore_model::ide::ide_tabs(&inputs, Some("t1"))).unwrap();
        let tabs = value["tabs"].as_array().cloned().unwrap_or_default();
        value["more"] = Value::Array(tabs[tabs.len().saturating_sub(count)..].to_vec());
        value["moreOpen"] = json!(true);
        self.apply(&value, false, cx);
    }

    /// #EXP-2696: where the strip's + (THE New button) sits (region
    /// coordinates: x, y, width).
    fn new_button_frame(&self, cx: &App) -> Option<(f32, f32, f32)> {
        let view = self.view.read(cx);
        view.placed_nodes()
            .iter()
            .filter(|n| n.owner.as_deref() == Some("ide_tabs") && n.part.as_deref() == Some("new"))
            .find_map(|n| view.frame(n.index))
            .map(|f| (f.x, f.y, f.w))
    }

    /// Where the strip's controls end (region coordinates): its tabs, their
    /// closes, the + and the +N. Right of this the band is empty.
    fn strip_right(&self, cx: &App) -> f32 {
        let view = self.view.read(cx);
        view.placed_nodes()
            .iter()
            .filter(|n| n.owner.as_deref() == Some("ide_tabs") && matches!(n.part.as_deref(), Some("tab" | "close" | "new" | "more")))
            .filter_map(|n| view.frame(n.index))
            .map(|f| f.x + f.w)
            .fold(0., f32::max)
    }

    /// The strip's pressable areas as laid out (region coordinates): each
    /// pressable node or overlay trigger with its x span, and where the
    /// controls end.
    #[cfg(test)]
    pub(crate) fn pressable_spans(&self, cx: &App) -> (Vec<(String, f32, f32)>, f32) {
        let view = self.view.read(cx);
        let spans = view
            .placed_nodes()
            .iter()
            .filter(|n| n.pressable || n.trigger_for.is_some())
            .filter_map(|n| view.frame(n.index).filter(|f| f.w > 0. && f.h > 0.).map(|f| (n.id.clone(), f.x, f.x + f.w)))
            .collect();
        (spans, self.strip_right(cx))
    }

    /// The open +N menu's frame (region coordinates) and the +N's.
    #[cfg(test)]
    pub(crate) fn more_menu_frame(&self, cx: &App) -> (Option<eui_core::surface::Frame>, Option<eui_core::surface::Frame>) {
        let view = self.view.read(cx);
        let menu = view.layers().iter().find(|l| l.owner == "ide_tabs_more").and_then(|l| view.frame(l.root));
        let more = view.index_of("ide_tabs.more").and_then(|i| view.frame(i));
        (menu, more)
    }

    /// The tab under the pointer, for the context menu and middle-click.
    fn hovered(&self) -> Option<Screen> {
        let index = (*self.hover.borrow())?;
        let key = self.keys.get(index)?;
        self.tabs.borrow().screens.get(key).cloned()
    }
}

fn with_panel(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut crate::screens::ScreensPanel, &mut Window, &mut gpui::Context<crate::screens::ScreensPanel>)) {
    if let Some(panel) = crate::screens::screens_for_window(window, cx) {
        panel.update(cx, |panel, cx| f(panel, window, cx));
    }
}

impl Render for TabBarRegion {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "TabBarRegion").entered();
        self.refresh(window, cx);
        let region = cx.weak_entity();
        let menu_region = region.clone();
        let (record, bounds) = (self.bounds.clone(), self.bounds.clone());
        let strip_right = self.strip_right(cx);
        // On the top band the strip sits inside the window's titlebar: a
        // press on a control is the strip's (never a window drag, never the
        // Linux window menu), a press on the empty rest is the titlebar's.
        let on_control = move |position: gpui::Point<gpui::Pixels>| bounds.get().is_none_or(|b| f32::from(position.x - b.origin.x) <= strip_right);
        let on_control_right = on_control.clone();
        let strip = div()
            .id("tab-bar")
            .size_full()
            .child(uicore_gpui::inline::region(&self.view))
            .on_mouse_down(gpui::MouseButton::Middle, move |_, window, cx| {
                let Some(screen) = region.read_with(cx, |region, _| region.hovered()).ok().flatten() else { return };
                cx.stop_propagation();
                with_panel(window, cx, |panel, window, cx| panel.close_screen(&screen, window, cx));
            })
            .pointer_context_menu(move |menu, _, cx| {
                let Some(screen) = menu_region.read_with(cx, |region, _| region.hovered()).ok().flatten() else { return menu };
                let (close, others, undock) = (screen.clone(), screen.clone(), screen.clone());
                let undockable = matches!(screen, Screen::Terminal { .. }) || screen.undockable();
                let menu = if undockable {
                    menu.item(crate::controls::pointer_label_item("Open in new window", false).on_click(move |_, window, cx| {
                        let undock = undock.clone();
                        with_panel(window, cx, |panel, window, cx| panel.undock_screen(&undock, window, cx));
                    }))
                } else {
                    menu
                };
                menu.item(crate::controls::pointer_label_item("Close", false).on_click(move |_, window, cx| {
                    let close = close.clone();
                    with_panel(window, cx, |panel, window, cx| panel.close_screen(&close, window, cx));
                }))
                .item(crate::controls::pointer_label_item("Close others", false).on_click(move |_, window, cx| {
                    let others = others.clone();
                    with_panel(window, cx, |panel, window, cx| panel.close_others_of(&others, window, cx));
                }))
                .item(crate::controls::pointer_label_item("Close all", false).on_click(|_, window, cx| {
                    with_panel(window, cx, |panel, window, cx| panel.close_every_tab(window, cx));
                }))
            });
        let dot = crate::new_composer::has_draft(cx)
            .then(|| self.new_button_frame(cx))
            .flatten()
            .map(|(x, y, w)| div().absolute().left(gpui::px(x + w - 9.)).top(gpui::px(y + 3.)).child(crate::new_composer::draft_dot(cx)));
        // A wrapper, so the strip's own listeners (the genUI view's, the
        // context menu) run before the stop below.
        div()
            .relative()
            .size_full()
            .on_children_prepainted(move |children, _, _| record.set(children.first().copied()))
            .on_mouse_down(gpui::MouseButton::Left, move |ev, _, cx| {
                if on_control(ev.position) {
                    cx.stop_propagation();
                }
            })
            .on_mouse_down(gpui::MouseButton::Right, move |ev, _, cx| {
                if on_control_right(ev.position) {
                    cx.stop_propagation();
                }
            })
            .child(strip)
            // #EXP-2696 (new-composer.json): THE New button's draft DOT while
            // the New composer keeps a draft.
            .children(dot)
    }
}

/// #EXP-2124: one team of the new-tab menu.
#[derive(Debug, Clone, PartialEq)]
struct NewTabTeamRow {
    id: String,
    name: String,
    owner: bool,
}

/// #EXP-2124 THE new-tab menu (sidebar-menus.json `newTabMenu`) as genUI
/// items: the Assistant (its name + the brand mark), a separator, one
/// submenu per team (its mark + name) holding THE New list (uicore's
/// `new_items`, the team menu's own), each value `<kind>:<teamId>`.
fn new_tab_menu_items(assistant: Option<&str>, teams: &[NewTabTeamRow]) -> Vec<Value> {
    let shape: Vec<domain::sidebar_menus::NewTabTeam> = teams.iter().map(|t| domain::sidebar_menus::NewTabTeam { id: t.id.clone(), owner: t.owner }).collect();
    domain::sidebar_menus::new_tab_menu(assistant.is_some(), &shape)
        .into_iter()
        .filter_map(|row| match row.id.as_str() {
            "assistant" => Some(json!({"label": assistant?, "value": "assistant", "icon": ASSISTANT_MARK})),
            domain::sidebar_menus::SIDEBAR_MENU_SEPARATOR => Some(json!({"kind": "separator"})),
            id => {
                let team = teams.iter().find(|t| Some(t.id.as_str()) == id.strip_prefix("team:"))?;
                let items: Vec<Value> = uicore_model::ide::new_items(team.owner)
                    .into_iter()
                    .map(|entry| json!({"label": entry.label, "value": format!("{}:{}", entry.value, team.id), "icon": entry.icon}))
                    .collect();
                Some(json!({"kind": "submenu", "label": team.name, "icon": team_mark_icon(&team.id), "items": items}))
            }
        })
        .collect()
}

/// #EXP-2124: the Assistant's mark: the brand logo filling the glyph's box (web
/// `AssistantMark`).
fn assistant_mark(size: f32, cx: &App) -> AnyElement {
    Icon::from(crate::icons::ExpIcon::Logo)
        .size(gpui::px(size))
        .flex_shrink_0()
        .text_color(cx.theme().foreground)
        .into_any_element()
}

struct TabHost {
    tabs: Rc<RefCell<OpenTabs>>,
    hover: Rc<RefCell<Option<usize>>>,
    marks: Rc<RefCell<TeamMarks>>,
    window: AnyWindowHandle,
    region: gpui::WeakEntity<TabBarRegion>,
}

impl TabHost {
    fn in_window(&self, cx: &mut App, f: impl FnOnce(&mut Window, &mut App) + 'static) {
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| f(window, cx));
        });
    }

    fn screen(&self, key: &str) -> Option<Screen> {
        self.tabs.borrow().screens.get(key).cloned()
    }
}

/// A strip part's tab index: `<tabs>…​.<index>`.
fn tab_index(component: &str) -> Option<usize> {
    component.contains("ide_tabs").then(|| component.rsplit('.').next()?.parse().ok()).flatten()
}

impl HostPlugin for TabHost {
    fn icon(&self, name: &str) -> Option<SharedString> {
        crate::exponential_ui_host::icon_path(name)
    }

    fn icon_element(&self, name: &str, size: f32, _color: Hsla, cx: &App) -> Option<AnyElement> {
        // #EXP-2124: the new-tab menu's Assistant and team marks.
        if name == ASSISTANT_MARK {
            return Some(assistant_mark(size, cx));
        }
        if let Some(team) = name.strip_prefix("ide:team:") {
            return Some(crate::user_avatar::team_avatar_of(self.marks.borrow().get(team).cloned().flatten(), size));
        }
        let key = name.strip_prefix("ide:tab:")?;
        let tabs = self.tabs.borrow();
        Some(match tabs.leads.get(key)? {
            crate::surface::RichTabStatus::Dot(tone) => crate::sidebar::rail_dot(*tone).into_any_element(),
            crate::surface::RichTabStatus::Glyph(icon) => icon.clone().with_size(gpui::px(size)).into_any_element(),
            crate::surface::RichTabStatus::None => div().size(gpui::px(size)).into_any_element(),
        })
    }

    fn on_hover(&self, component_id: &str, hovered: bool, _cx: &mut App) {
        let Some(index) = tab_index(component_id) else { return };
        let mut hover = self.hover.borrow_mut();
        if hovered {
            *hover = Some(index);
        } else if *hover == Some(index) {
            *hover = None;
        }
    }

    fn on_action(&self, event: &ActionEvent, cx: &mut App) {
        if event.name != "ide_tab" {
            return;
        }
        let action = event.context["action"].as_str().unwrap_or_default().to_string();
        let payload = event.payload.clone().unwrap_or(Value::Null);
        let chosen = event.context["value"].as_str().or(payload["value"].as_str()).map(str::to_string);
        let region = self.region.clone();
        match action.as_str() {
            "open" => {
                let Some(screen) = chosen.and_then(|key| self.screen(&key)) else { return };
                self.in_window(cx, move |window, cx| {
                    let _ = region.update(cx, |region, cx| {
                        region.more = None;
                        cx.notify();
                    });
                    with_panel(window, cx, |panel, window, cx| panel.open_screen(screen, window, cx));
                });
            }
            "close" => {
                let Some(screen) = chosen.and_then(|key| self.screen(&key)) else { return };
                self.in_window(cx, move |window, cx| with_panel(window, cx, |panel, window, cx| panel.close_screen(&screen, window, cx)));
            }
            // #EXP-1741: the + opens the composer page (Home), not a terminal;
            // #EXP-2124: the + opens THE new-tab menu (its anchor), so `new`
            // only comes from a strip without it.
            // #EXP-2696: THE New composer, floating.
            "new" => self.in_window(cx, |window, cx| crate::composer_dialog::open_new(window, cx, navigation::ChatSeed::default())),
            // #EXP-2124: a pick of the new-tab menu: the Assistant's chat, or
            // New › <kind> of a team (the team menu's own verbs).
            "new_menu" => {
                let Some(value) = chosen else { return };
                self.in_window(cx, move |window, cx| match value.split_once(':') {
                    None if value == "assistant" => {
                        if let Some(assistant) = crate::session_data::my_assistant_anywhere(None, cx) {
                            navigate(window, cx, Screen::Agent { agent_id: assistant.id });
                        }
                    }
                    Some((kind, team)) => new_in_team(team.to_string(), kind, window, cx),
                    None => {}
                });
            }
            "reorder" => {
                let Some((screen, to)) = chosen.and_then(|key| self.screen(&key)).zip(payload["to"].as_u64()) else { return };
                self.in_window(cx, move |window, cx| with_panel(window, cx, |panel, _, cx| panel.move_tab(&screen, to as usize, cx)));
            }
            "more" => {
                let hidden: Vec<String> = payload["values"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
                self.in_window(cx, move |_, cx| {
                    let _ = region.update(cx, |region, cx| {
                        region.more = Some(hidden);
                        cx.notify();
                    });
                });
            }
            "more_closed" if payload["open"] == json!(false) => self.in_window(cx, move |_, cx| {
                let _ = region.update(cx, |region, cx| {
                    region.more = None;
                    cx.notify();
                });
            }),
            _ => {}
        }
    }
}

/// What the header region leaves to [`SidebarRegion`]: the rows and the
/// corners.
const HEADER_PRUNED: &[&str] = &["ide_nav", "scroll", GETTING_STARTED, "corner"];

/// The left column's header (#EXP-1725): the team switcher, the inbox,
/// search and new, the rail toggle: `sidebar.json`'s header and its
/// switcher menu, mounted on their own so the header stays fixed while the
/// rail and the settings nav slide under it.
pub(crate) struct HeaderRegion {
    view: Entity<SurfaceView>,
    team: Rc<RefCell<Option<Option<crate::markdown::CachedImage>>>>,
    shown: Option<Value>,
}

impl HeaderRegion {
    pub(crate) fn new(nav: Entity<Navigation>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx: &mut gpui::Context<Self>| {
            let team = Rc::new(RefCell::new(None));
            let host = Rc::new(HeaderHost { team: team.clone(), nav, window: window.window_handle(), region: cx.weak_entity() });
            let mut doc = uicore_gpui::inline::document(uicore_docs::doc("sidebar").expect("the factory sidebar"));
            uicore_gpui::inline::without(&mut doc, HEADER_PRUNED);
            uicore_gpui::inline::set_prop(&mut doc, "sidebar", "collapsed", json!(false));
            let theme = uicore_gpui::inline::theme(&eui_core::themes::default_theme());
            let view = uicore_gpui::inline::mount(&doc, &uicore_data::Feed::new(), theme, host, Mode::Dark, window, cx);
            Self { view, team, shown: None }
        })
    }

    /// #EXP-2027: the brand (no team is active: the team switcher is gone;
    /// its menu keeps the Local desktops), the inbox, search and New issue.
    pub(crate) fn refresh(&mut self, nav: &Entity<Navigation>, cx: &mut gpui::Context<Self>) {
        let locals = crate::local_desktops::entries(cx);
        let on_local = locals.iter().any(|(_, _, current)| *current);
        let sections = vec![json!({
            "kind": "local", "id": "local", "label": "Local desktops",
            "entries": locals.iter().map(|(id, name, current)| json!({"kind": "local", "id": id, "name": name, "current": current, "dotIcon": Value::Null})).collect::<Vec<_>>(),
        })];
        let name = locals.iter().find(|(_, _, current)| *current).map(|(_, name, _)| name.clone()).unwrap_or_else(|| "Exponential".to_string());
        let value = json!({
            "switcher": {"current": {"name": name}, "sections": sections},
            "ide": {"teamMark": "brand-exponential", "chevron": if locals.is_empty() { Value::Null } else { json!("nav-team-switcher") }, "inbox": "ide:inbox", "noBoard": active_board_id(nav, cx).is_none(), "signedIn": false, "onLocal": on_local},
        });
        if self.shown.as_ref() == Some(&value) {
            self.view.update(cx, |_, cx| cx.notify());
            return;
        }
        self.shown = Some(value.clone());
        self.view.update(cx, |view, cx| {
            let _ = view.set_data("/shell/switcher", Some(value["switcher"].clone()), cx);
            let _ = view.set_data("/shell/ide", Some(value["ide"].clone()), cx);
        });
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.view.update(cx, |view, cx| {
            view.escape(window, cx);
        });
    }
}

impl Render for HeaderRegion {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "HeaderRegion").entered();
        div().w_full().child(self.view.clone())
    }
}

struct HeaderHost {
    team: Rc<RefCell<Option<Option<crate::markdown::CachedImage>>>>,
    nav: Entity<Navigation>,
    window: AnyWindowHandle,
    region: gpui::WeakEntity<HeaderRegion>,
}

impl HeaderHost {
    fn in_window(&self, cx: &mut App, f: impl FnOnce(&mut Window, &mut App) + 'static) {
        let handle = self.window;
        let region = self.region.clone();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = region.update(cx, |region, cx| region.close_menu(window, cx));
                f(window, cx);
                window.refresh();
            });
        });
    }
}

impl HostPlugin for HeaderHost {
    fn icon(&self, name: &str) -> Option<SharedString> {
        crate::exponential_ui_host::icon_path(name)
    }

    fn icon_element(&self, name: &str, size: f32, color: Hsla, cx: &App) -> Option<AnyElement> {
        match name {
            "ide:team" => Some(crate::user_avatar::team_avatar_of(self.team.borrow().clone().flatten(), 28.)),
            "ide:inbox" => Some(crate::inbox_popover::InboxButton::new(self.nav.clone()).into_any_element()),
            _ => {
                let (badge, glyph) = name.strip_prefix("ide:badge:count:")?.split_once('|')?;
                let path = crate::exponential_ui_host::icon_path(glyph)?;
                let corner = crate::sidebar::rail_badge_element(parse_count(badge)?, 12., cx);
                Some(uicore_gpui::glyphs::cornered(gpui::svg().path(path).size(gpui::px(size)).text_color(color).into_any_element(), corner, size))
            }
        }
    }

    fn on_function_call(&self, event: &FunctionCallEvent, cx: &mut App) {
        let nav = self.nav.clone();
        let args = event.args.clone();
        match (event.name.as_str(), event.component_id.as_str()) {
            ("ede_start_menu", _) => self.in_window(cx, |window, cx| crate::search_sheet::open_search(window, cx)),
            ("ede_launch", "new" | "rail_new") => self.in_window(cx, move |window, cx| {
                if let Some(board) = crate::navigation::new_issue_board(&nav, cx) {
                    crate::issue_draft_screen::open_new_from_rail(window, cx, board);
                }
            }),
            ("ede_switcher", _) => self.in_window(cx, move |window, cx| {
                let id = args["id"].as_str().unwrap_or_default().to_string();
                match (args["action"].as_str(), args["kind"].as_str()) {
                    (Some("pick"), Some("local")) => {
                        crate::local_desktops::enter(&id, cx);
                    }
                    (Some("new"), _) => {
                        crate::local_desktops::create(cx);
                    }
                    (Some("connect"), _) => crate::local_desktops::leave(cx),
                    _ => {}
                }
            }),
            _ => {}
        }
    }

    fn on_action(&self, event: &ActionEvent, cx: &mut App) {
        if event.name != "ide_switcher" {
            return;
        }
        let action = event.context["action"].as_str().unwrap_or_default().to_string();
        self.in_window(cx, move |window, cx| match action.as_str() {
            "new_team" => window.dispatch_action(Box::new(crate::actions::CreateTeam), cx),
            "join_team" => window.dispatch_action(Box::new(crate::actions::JoinTeam), cx),
            _ => {}
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rows_count_reaches_the_document() {
        let input = IdeSidebarInput {
            screen: "home".into(),
            chats: IdeCount { count: 2, tone: IdeTone::Attention },
            devices_open: true,
            teams: vec![IdeTeamInput { id: "t1".into(), name: "Acme".into(), mark: "ide:team:t1".into(), open: true, owner: true, items: vec![IdeItemInput { kind: "board".into(), id: "b1".into(), name: "Web".into(), icon: "ide:board:b1".into(), ..Default::default() }], layout: Vec::new() }],
            ..Default::default()
        };
        let value = shaped(&input, &HashMap::new(), &RowExtras::default());
        // Home leads, Chats carries its count.
        assert_eq!(value["nav"][1]["dotIcon"], "ide:count:attention:2");
        let counted = IdeSidebarInput { needs_you: 5, drafts: 120, ..input.clone() };
        let counted = shaped(&counted, &HashMap::new(), &RowExtras::default());
        assert_eq!(counted["nav"][1]["dotIcon"], "ide:count:attention:5");
        assert_eq!(counted["nav"][3]["dotIcon"], "ide:count:muted:99+");
        // #EXP-2027: every team row knows its team; #EXP-2685: no row
        // carries a `hover`.
        assert!(value["teams"][0]["rows"][1].get("hover").is_none());
        assert_eq!(value["teams"][0]["rows"][1]["team"], "t1");
    }

    /// #EXP-2027: New folder lands after the team's placed nodes.
    #[test]
    fn a_new_folder_lands_after_the_placed_nodes() {
        let entry = |id: &str, kind: SidebarEntryKind, parent: Option<&str>, sort_order: f64| SidebarEntry { id: id.into(), kind, target_id: (kind == SidebarEntryKind::Item).then(|| format!("t-{id}")), parent_id: parent.map(Into::into), name: None, sort_order };
        let entries = vec![entry("f1", SidebarEntryKind::Folder, None, 2.), entry("e1", SidebarEntryKind::Item, Some("f1"), 7.), entry("e2", SidebarEntryKind::Item, None, 3.)];
        let writes = new_folder_writes(&entries, "fn");
        assert_eq!(writes.created_folder_id.as_deref(), Some("fn"));
        assert_eq!(writes.upserts[0].sort_order, 4.);
        assert_eq!(writes.upserts[0].name.as_deref(), Some("New folder"));
        assert_eq!(new_folder_writes(&[], "fn").upserts[0].sort_order, 1.);
    }

    /// #EXP-2027: one List for the teams and Active: an Active row joins
    /// the team it is dropped into (its own team only); a row never moves
    /// to another team.
    #[test]
    fn a_tree_drop_stays_in_its_team() {
        let item = |kind: &str, id: &str| IdeItemInput { kind: kind.into(), id: id.into(), name: id.into(), icon: String::new(), ..Default::default() };
        let team = |id: &str, items: Vec<IdeItemInput>| IdeTeamInput { id: id.into(), name: id.into(), mark: String::new(), open: true, owner: true, items, layout: Vec::new() };
        let input = IdeSidebarInput { teams: vec![team("t1", vec![item("board", "b1"), item("agent", "a1")]), team("t2", vec![item("board", "b9")])], ..Default::default() };
        let session = |id: &str| -> Option<domain::rows::SessionRow> {
            let team = if id == "s9" { "t2" } else { "t1" };
            let parent = (id == "s5").then_some("s1");
            serde_json::from_value(json!({"id": id, "team_id": team, "parent_id": parent, "status": "idle"})).ok()
        };
        let mv = |id: &str, after: Option<&str>, into: Option<&str>| SidebarMove { id: id.into(), before: None, after: after.map(Into::into), into: into.map(Into::into) };
        // An Active row of t1 after a t1 row: appended, then moved there.
        let (to, writes) = tree_move(&input, &mv("active:s1", Some("b1"), None), |_| Vec::new(), session, "f").expect("the drop");
        assert_eq!(to, "t1");
        assert!(writes.upserts.iter().any(|w| w.target_id.as_deref() == Some("s1") && w.sort_order == 2.));
        // Into the team row: after its last row.
        let (_, writes) = tree_move(&input, &mv("active:s1", None, Some("t1")), |_| Vec::new(), session, "f").expect("into the team");
        assert!(writes.upserts.iter().any(|w| w.target_id.as_deref() == Some("s1") && w.sort_order == 3.));
        // A Chats row of t1 (the same `active:` key): into another team's
        // row, a child session: refused.
        assert!(tree_move(&input, &mv("active:s1", None, Some("t2")), |_| Vec::new(), session, "f").is_none());
        assert!(tree_move(&input, &mv("active:s5", Some("b1"), None), |_| Vec::new(), session, "f").is_none());
        // Another team's session, a row across teams, an Active row onto Active.
        assert!(tree_move(&input, &mv("active:s9", Some("b1"), None), |_| Vec::new(), session, "f").is_none());
        assert!(tree_move(&input, &mv("b9", Some("b1"), None), |_| Vec::new(), session, "f").is_none());
        assert!(tree_move(&input, &mv("active:s1", Some("active:s9"), None), |_| Vec::new(), session, "f").is_none());
        // Inside a team: a plain move.
        assert!(tree_move(&input, &mv("a1", None, None).clone(), |_| Vec::new(), session, "f").is_none());
        assert!(tree_move(&input, &SidebarMove { id: "a1".into(), before: Some("b1".into()), after: None, into: None }, |_| Vec::new(), session, "f").is_some());
    }

    /// #FEED-232: a glyph name reads back as THE count badge.
    #[test]
    fn a_count_glyph_parses_back() {
        assert!(matches!(parse_count("attention:3"), Some(crate::sidebar::RailBadge::Count(3, crate::surface::BadgeTone::Attention))));
        assert!(matches!(parse_count("muted:99+"), Some(crate::sidebar::RailBadge::Count(100, crate::surface::BadgeTone::Muted))));
        assert!(parse_count("amber:3").is_none());
    }

    /// #EXP-1616: only eCode PRs (their url) of the team make the tree.
    #[test]
    fn the_pr_tree_reads_ecode_prs_off_their_url() {
        assert_eq!(ecode_repo_name("https://exponential.at/t/acme/repos/engine/pulls/12"), Some("engine"));
        assert_eq!(ecode_repo_name("https://github.com/acme/engine/pull/12"), None);
        assert_eq!(ecode_repo_name("https://exponential.at/t/acme/repos/engine/pulls/x"), None);
        let pull = |id: &str, team: &str, url: &str, number: i64, head: &str, base: &str| {
            serde_json::from_value::<domain::rows::PullRequestRow>(json!({
                "id": id, "team_id": team, "repository_id": "r1", "url": url, "number": number, "title": id, "head": head, "base": base, "state": "open",
            }))
            .unwrap()
        };
        let url = |n: i64| format!("https://exponential.at/t/acme/repos/engine/pulls/{n}");
        let pulls = vec![
            pull("p1", "t1", &url(1), 1, "sync", "main"),
            pull("p2", "t1", &url(2), 2, "sync-tests", "sync"),
            pull("gh", "t1", "https://github.com/acme/engine/pull/3", 3, "x", "main"),
            pull("other", "t2", &url(4), 4, "y", "main"),
        ];
        let repos = ecode_repos("t1", &pulls, &HashMap::new());
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].name, "engine");
        let rows: Vec<(&str, usize, &str)> = repos[0].prs.iter().map(|p| (p.identifier.as_str(), p.depth, p.subtitle.as_str())).collect();
        assert_eq!(rows, vec![("#1", 0, "sync → main"), ("#2", 1, "sync-tests → sync")]);
    }

    /// #EXP-1616: the tree's rows land in the document's Section{tree}.
    #[test]
    fn the_pr_tree_fills_its_section() {
        let doc = uicore_gpui::inline::document(uicore_docs::doc("sidebar").expect("the sidebar"));
        let input = IdeSidebarInput {
            repos: vec![IdeRepoInput { id: "r1".into(), name: "engine".into(), prs: vec![IdePrInput { id: "p1".into(), identifier: "#1".into(), title: "Sync".into(), subtitle: "sync → main".into(), depth: 0, session: None }] }],
            ..Default::default()
        };
        let value = shaped(&input, &HashMap::new(), &RowExtras::default());
        let tree = serde_json::to_value(with_pr_tree(&doc, &value["prs"]).expect("the tree")).unwrap();
        fn find<'a>(node: &'a Value, id: &str) -> Option<&'a Value> {
            if node["id"] == id {
                return Some(node);
            }
            node["children"].as_array().into_iter().flatten().chain(node["slots"].as_object().into_iter().flat_map(|slots| slots.values())).find_map(|c| find(c, id))
        }
        let section = find(&tree, "ide_prs_tree").expect("the list");
        assert_eq!(section["component"], "List");
        assert_eq!(section["props"]["divided"], false);
        let rows = section["children"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["props"]["title"], "engine");
        assert_eq!(rows[0]["props"]["depth"], 0);
        assert_eq!(rows[1]["props"]["identifier"], "#1");
        assert_eq!(rows[1]["props"]["subtitle"], "sync → main");
        assert_eq!(rows[1]["props"]["depth"], 1);
        assert_eq!(rows[1]["on"]["press"]["event"]["context"], json!({"kind": "repo", "id": "r1"}));
    }

    fn find_node<'a>(node: &'a Value, id: &str) -> Option<&'a Value> {
        if node["id"] == id {
            return Some(node);
        }
        node["children"].as_array().into_iter().flatten().chain(node["slots"].as_object().into_iter().flat_map(|slots| slots.values())).find_map(|c| find_node(c, id))
    }

    /// #EXP-2124: every menu the sidebar document spells out is its table
    /// row (sidebar-menus.json), item for item (the shortcut as Linux and
    /// Windows write it).
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_document_menus_are_the_table() {
        let doc = uicore_docs::doc("sidebar").expect("the sidebar").json();
        for (node, kind, input, hidden) in menu_nodes() {
            let found = find_node(&doc["root"], &node).unwrap_or_else(|| panic!("{node} is in the document"));
            assert_eq!(found["component"], "Menu", "{node}");
            assert_eq!(found["props"]["items"], Value::Array(table_menu_items(kind, input, hidden)), "{node} = the {kind} table row");
            if kind != "team" || node == "ide_team_menu" {
                assert_eq!(found["props"]["openOn"], "contextmenu", "{node} opens on a right-click");
            }
        }
        // #EXP-2109: the hover + is THE New list, the hover `…` has no New.
        for (node, owner) in [("ide_team_add", true), ("ide_team_add_member", false)] {
            let found = find_node(&doc["root"], node).unwrap_or_else(|| panic!("{node} is in the document"));
            let want: Vec<Value> = uicore_model::ide::new_items(owner).into_iter().map(|e| json!({"label": e.label, "value": e.value, "icon": e.icon})).collect();
            assert_eq!(found["props"]["items"], Value::Array(want), "{node}");
        }
        let trailing = find_node(&doc["root"], "ide_team_trailing").expect("the team row's trailing slot");
        let order: Vec<&str> = trailing["children"].as_array().unwrap().iter().filter_map(|c| c["id"].as_str()).collect();
        assert_eq!(order, ["ide_team_dot", "ide_team_add", "ide_team_add_member", "ide_team_more", "ide_team_fold"]);
        let more = find_node(&doc["root"], "ide_team_more").expect("the team row's `…`");
        let ids: Vec<&str> = more["props"]["items"].as_array().unwrap().iter().map(|i| i["value"].as_str().unwrap_or("separator")).collect();
        assert_eq!(ids, domain::header_actions::header_menu(&domain::sidebar_menus::sidebar_item_menu("team", Default::default())));
        // Every row kind of the table has its menu in the document.
        let kinds: Vec<&str> = menu_nodes().into_iter().map(|(_, kind, _, _)| kind).collect();
        for kind in domain::sidebar_menus::sidebar_menu_kinds() {
            assert!(kinds.contains(&kind), "{kind} has no menu");
        }
    }

    /// #EXP-2124: a row knows which menu it opens and where Move to folder
    /// can put it.
    #[test]
    fn rows_carry_their_menu() {
        let item = |kind: &str, id: &str| IdeItemInput { kind: kind.into(), id: id.into(), name: id.into(), icon: String::new(), ..Default::default() };
        let layout = vec![
            IdeLayoutEntry { id: "f1".into(), kind: "folder".into(), target_id: None, parent_id: None, name: Some("Work".into()), sort_order: 1. },
            IdeLayoutEntry { id: "e1".into(), kind: "item".into(), target_id: Some("b2".into()), parent_id: Some("f1".into()), name: None, sort_order: 2. },
        ];
        let team = |id: &str, owner: bool| IdeTeamInput { id: id.into(), name: id.into(), mark: String::new(), open: true, owner, items: vec![item("board", "b1"), item("board", "b2"), item("agent", "a1"), item("app", "p1")], layout: layout.clone() };
        let input = IdeSidebarInput {
            devices: vec![IdeDeviceInput { id: "d1".into(), name: "Mint".into(), icon: String::new(), online: true, team_mark: None }, IdeDeviceInput { id: "d2".into(), name: "Box".into(), icon: String::new(), online: false, team_mark: Some("ide:team:t1".into()) }],
            devices_open: true,
            teams: vec![team("t1", true)],
            active: vec![IdeActiveInput { id: "s1".into(), title: "Chat".into(), icon: String::new(), session_ids: vec!["s1".into()], team_mark: None, team: Some("t1".into()) }],
            assistant: Some(uicore_model::ide::IdeAssistantInput { id: "as1".into(), name: "Bro".into(), unread: 0, needs_you: false }),
            ..Default::default()
        };
        let extras = RowExtras { deletable: ["s1".to_string()].into_iter().collect(), editing_device: Some("d1".into()), getting_started: true, ..Default::default() };
        let value = shaped(&input, &HashMap::new(), &extras);
        assert_eq!(value["nav"][0]["id"], "assistant");
        assert_eq!(value["nav"][0]["icon"], ASSISTANT_MARK);
        assert_eq!(value["devices"][1]["menu"], "device-mine");
        assert_eq!(value["devices"][1]["editing"], true);
        assert_eq!(value["devices"][2]["menu"], "device-other");
        let rows = value["teams"][0]["rows"].as_array().unwrap();
        let row = |id: &str| rows.iter().find(|r| r["id"] == id).unwrap().clone();
        assert_eq!(row("b1")["menu"], "board-owner");
        assert_eq!(row("a1")["menu"], "agent-owner");
        assert_eq!(row("p1")["menu"], "app");
        // A top-level item: the folders, New folder; one inside: the others,
        // New folder, Top level.
        let values = |id: &str| row(id)["moveItems"].as_array().unwrap().iter().map(|i| i["value"].as_str().unwrap_or("-").to_string()).collect::<Vec<_>>();
        assert_eq!(values("b1"), ["folder:f1", "-", "new-folder"]);
        assert_eq!(values("b2"), ["new-folder", "top-level"]);
        let active = value["tree"].as_array().unwrap().iter().find(|r| r["kind"] == "active").unwrap();
        assert_eq!(active["menu"], "active-delete");
        assert_eq!(value["gettingStarted"], true);
        let member = IdeSidebarInput { teams: vec![team("t1", false)], ..input };
        let value = shaped(&member, &HashMap::new(), &RowExtras::default());
        let rows = value["teams"][0]["rows"].as_array().unwrap();
        assert_eq!(rows.iter().find(|r| r["id"] == "b1").unwrap()["menu"], "board");
        assert_eq!(rows.iter().find(|r| r["id"] == "a1").unwrap()["menu"], "agent");
    }

    /// #EXP-2555: a screen change written as its flipped `selected` flags
    /// alone gives the rows a whole reshape gives; one that moves more than
    /// the flags (a row comes or goes, a Pull requests row lights) asks for
    /// the reshape.
    #[test]
    fn selection_flips_equal_a_whole_reshape() {
        let item = |kind: &str, id: &str| IdeItemInput { kind: kind.into(), id: id.into(), name: id.into(), icon: String::new(), session_ids: if kind == "session" { vec![format!("{id}-child")] } else { Vec::new() }, ..Default::default() };
        let layout = vec![
            IdeLayoutEntry { id: "f1".into(), kind: "folder".into(), target_id: None, parent_id: None, name: Some("Work".into()), sort_order: 1. },
            IdeLayoutEntry { id: "e1".into(), kind: "item".into(), target_id: Some("b2".into()), parent_id: Some("f1".into()), name: None, sort_order: 2. },
        ];
        let team = |id: &str, open: bool| IdeTeamInput { id: id.into(), name: id.into(), mark: String::new(), open, owner: true, items: vec![item("board", &format!("{id}b1")), item("board", "b2"), item("agent", &format!("{id}a1")), item("session", &format!("{id}s1")), item("repository", &format!("{id}r1"))], layout: layout.clone() };
        let input = IdeSidebarInput {
            devices: vec![IdeDeviceInput { id: "d1".into(), name: "Mint".into(), icon: String::new(), online: true, team_mark: None }],
            devices_open: true,
            teams: vec![team("t1", true), team("t2", true), team("t3", false)],
            active: vec![IdeActiveInput { id: "c1".into(), title: "Chat".into(), icon: String::new(), session_ids: vec!["c1x".into()], team_mark: None, team: Some("t1".into()) }],
            assistant: Some(uicore_model::ide::IdeAssistantInput { id: "as1".into(), name: "Bro".into(), unread: 0, needs_you: false }),
            repos: vec![IdeRepoInput { id: "rp".into(), name: "rp".into(), prs: vec![IdePrInput { id: "pr1".into(), identifier: "#1".into(), title: "One".into(), subtitle: "a → b".into(), depth: 0, session: Some("prchat".into()) }] }],
            drafts: 0,
            needs_you: 0,
            ..Default::default()
        };
        let screens = [
            "home", "chats", "ci", "drafts", "needs-you", "board:t1b1", "board:t2b1", "board:b2", "board:t3b1", "agent:t1a1", "agent:as1", "chat:t1s1", "session:t2s1-child", "chat:c1", "session:c1x",
            "repo:t1r1", "repo:rp", "chat:prchat", "device:d1", "device-settings:d1", "settings",
        ];
        let extras = RowExtras::default();
        let mut quick = 0;
        for from in screens {
            for to in screens {
                let mut shown = shaped(&IdeSidebarInput { screen: from.into(), ..input.clone() }, &HashMap::new(), &extras);
                let next = IdeSidebarInput { screen: to.into(), ..input.clone() };
                let whole = shaped(&next, &HashMap::new(), &extras);
                let Some(flips) = selection_flips(&shown, &ide_sidebar(&next)) else {
                    let moved = [from, to].iter().any(|s| matches!(*s, "drafts" | "needs-you" | "repo:rp" | "chat:prchat"));
                    assert!(moved, "{from} → {to}: only flags moved, yet a whole reshape");
                    continue;
                };
                for (pointer, on) in flips {
                    *shown.pointer_mut(&pointer).expect("a shown flag") = json!(on);
                }
                assert_eq!(shown, whole, "{from} → {to}");
                quick += 1;
            }
        }
        assert!(quick > 250, "{quick} quick switches");
        // Board → board: the two rows' flags, in their team's rows and the tree.
        let shown = shaped(&IdeSidebarInput { screen: "board:t1b1".into(), ..input.clone() }, &HashMap::new(), &extras);
        let flips = selection_flips(&shown, &ide_sidebar(&IdeSidebarInput { screen: "board:t2b1".into(), ..input.clone() })).unwrap();
        assert_eq!(flips.len(), 4, "{flips:?}");
    }

    /// #EXP-2171 (sidebar-tree.json `repositoryRow`): a repository row opens
    /// its menu and carries its trailing side: the checks chip's state and
    /// label, else the GitHub mark, else nothing.
    #[test]
    fn repository_rows_carry_their_trailing() {
        use domain::sidebar_tree::{RepositoryChecks, RepositoryTrailing, RepositoryTrailingKind};
        let item = |id: &str| IdeItemInput { kind: "repository".into(), id: id.into(), name: id.into(), icon: "action-repository".into(), ..Default::default() };
        let input = IdeSidebarInput {
            teams: vec![IdeTeamInput { id: "t1".into(), name: "t1".into(), mark: String::new(), open: true, owner: false, items: vec![item("r1"), item("r2"), item("r3")], layout: Vec::new() }],
            screen: "repo:r2".into(),
            ..Default::default()
        };
        let mut extras = RowExtras::default();
        extras.repositories.insert("r1".into(), Some(RepositoryTrailing { kind: RepositoryTrailingKind::Checks, state: Some(RepositoryChecks::Failure) }));
        extras.repositories.insert("r2".into(), Some(RepositoryTrailing { kind: RepositoryTrailingKind::Github, state: None }));
        extras.repositories.insert("r3".into(), None);
        let value = shaped(&input, &HashMap::new(), &extras);
        let rows = value["teams"][0]["rows"].as_array().unwrap();
        let row = |id: &str| rows.iter().find(|r| r["id"] == id).unwrap().clone();
        assert_eq!(row("r1")["menu"], "repository");
        assert_eq!(row("r1")["checks"], "failure");
        assert_eq!(row("r1")["checksLabel"], json!(domain::repo_page::REPO_PAGE.copy.checks.failure.label));
        assert_eq!(row("r1")["trailing"], "checks");
        assert_eq!(row("r2")["trailing"], "github");
        assert_eq!(row("r2")["checks"], Value::Null);
        assert_eq!(row("r2")["selected"], true);
        assert_eq!(row("r3")["trailing"], Value::Null);
    }

    /// #EXP-2124 Move to folder: into a folder, out to the top level, into
    /// a new folder (named in place).
    #[test]
    fn move_to_folder_writes() {
        let entry = |id: &str, kind: SidebarEntryKind, target: Option<&str>, parent: Option<&str>, sort_order: f64| SidebarEntry { id: id.into(), kind, target_id: target.map(Into::into), parent_id: parent.map(Into::into), name: None, sort_order };
        let items: Vec<String> = ["b1", "b2", "a1"].iter().map(|s| s.to_string()).collect();
        let entries = vec![entry("f1", SidebarEntryKind::Folder, None, None, 1.), entry("e1", SidebarEntryKind::Item, Some("b2"), Some("f1"), 2.), entry("e3", SidebarEntryKind::Item, Some("a1"), Some("f1"), 3.)];
        let into = move_writes(&items, &entries, "b1", &MoveTarget::Folder("f1".into()), "fx").expect("into the folder");
        assert!(into.upserts.iter().any(|w| w.target_id.as_deref() == Some("b1") && w.parent_id.as_deref() == Some("f1")));
        let out = move_writes(&items, &entries, "b2", &MoveTarget::TopLevel, "fx").expect("to the top level");
        assert!(out.upserts.iter().any(|w| w.target_id.as_deref() == Some("b2") && w.parent_id.is_none()));
        assert!(move_writes(&items, &entries, "b1", &MoveTarget::TopLevel, "fx").is_none(), "already top level");
        let fresh = move_writes(&items, &entries, "b1", &MoveTarget::NewFolder, "fn").expect("a new folder");
        assert_eq!(fresh.created_folder_id.as_deref(), Some("fn"));
        assert!(fresh.upserts.iter().any(|w| w.id.as_deref() == Some("fn") && w.kind == SidebarEntryKind::Folder));
        assert!(fresh.upserts.iter().any(|w| w.target_id.as_deref() == Some("b1") && w.parent_id.as_deref() == Some("fn")));
    }

    /// #EXP-2124: THE new-tab menu: the Assistant, a separator, each team's
    /// New list as its submenu (values `<kind>:<team>`).
    #[test]
    fn the_new_tab_menu_lists_the_assistant_then_the_teams() {
        let teams = vec![NewTabTeamRow { id: "t1".into(), name: "Acme".into(), owner: true }, NewTabTeamRow { id: "t2".into(), name: "Beta".into(), owner: false }];
        let items = new_tab_menu_items(Some("Bro"), &teams);
        assert_eq!(items[0], json!({"label": "Bro", "value": "assistant", "icon": ASSISTANT_MARK}));
        assert_eq!(items[1], json!({"kind": "separator"}));
        assert_eq!(items[2]["label"], "Acme");
        assert_eq!(items[2]["icon"], "ide:team:t1");
        let values: Vec<&str> = items[2]["items"].as_array().unwrap().iter().map(|i| i["value"].as_str().unwrap()).collect();
        assert_eq!(values, ["session:t1", "agent:t1", "app:t1", "board:t1", "repository:t1"]);
        assert_eq!(items[3]["items"], json!([{"label": "Chat", "value": "session:t2", "icon": "action-chat"}]));
        assert_eq!(new_tab_menu_items(None, &teams)[0]["label"], "Acme");
        assert_eq!(new_tab_menu_items(Some("Bro"), &[]).len(), 1);
    }

    /// #EXP-2685: the rows a forced hover names, and nothing writes `hover`.
    #[test]
    fn the_row_templates_are_the_documents_rows() {
        let source = uicore_docs::doc("sidebar").expect("the sidebar");
        assert!(!source.source.contains("$hover"), "no row reads a `hover` field");
        let doc = uicore_gpui::inline::document(source);
        let mut rows = Vec::new();
        row_templates(&uicore_gpui::inline::root_json(&doc).expect("a root"), &mut rows);
        for row in ["ide_team_row", "ide_board_owner_row", "ide_board_child_row", "ide_folder_row", "ide_device_mine_row", "ide_devices_row"] {
            assert!(rows.iter().any(|r| r == row), "{row} in {rows:?}");
        }
    }

    #[test]
    fn the_document_prunes_only_nodes_it_has() {
        let doc = uicore_docs::doc("sidebar").expect("the sidebar");
        for id in PRUNED.iter().chain(HEADER_PRUNED).chain(FOOTER_PRUNED).chain([&CORNER]) {
            assert!(doc.source.lines().any(|l| l.starts_with(&format!("{id} = "))), "{id}");
        }
    }
}
