//! Per-window screen routing (masterplan-v3 §4.2 — "sidebar selection →
//! center content swap"; the desktop analog of the web's TanStack routes
//! under `routes/t/$teamSlug/`).
//!
//! Model: every shell window owns one [`Navigation`] entity — the active
//! team + the current [`Screen`] + a back stack. Views observe it
//! (`cx.observe`) and re-render on change; the `screens::ScreensPanel` in the
//! center dock swaps its content on the current screen.
//!
//! The entities live in a window-keyed registry global so BOTH construction
//! paths reach the same instance: the `Shell` shell creates it, and
//! panels rebuilt by the §3.3 `register_panel` cold-restore path (which only
//! get `(window, cx)`) look it up by `WindowId`. The `Shell` removes the
//! entry on window release.
//!
//! Chrome affordances dispatch typed actions (`crate::actions` — §3.6);
//! [`init`] registers **App-global** handlers that resolve the active window
//! and call [`navigate`]. Global handlers are load-bearing here: menu items
//! render in the `Root` overlay layer, so an element-tree `.on_action` on the
//! team div would never see actions dispatched from an open menu.
//! In-tree click handlers that already hold `(window, cx)` (issue rows,
//! sidebar items) may call [`navigate`] directly.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyWindowHandle, App, AppContext as _, Entity, Global, Window, WindowId,
};
use sync::Store;

use crate::actions::{
    GoBack, GoForward, NewIssue, OpenAbout, OpenInbox, OpenIssue, OpenMyIssues, OpenBoard,
    OpenSettings,
    OpenSourceControl, OpenWhatsNew, SwitchTeam, SyncNow,
};

/// #EXP-2027: what a team menu's New › page creates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NewItemKind {
    Board,
    Agent,
    App,
    /// #EXP-2171: New › Repository (repo-page.json NEW › REPOSITORY).
    Repository,
}

/// One center TAB (§4.2, reworked): the center pane is tab-based — every
/// `Screen` value identifies one openable tab (issues and files can be open
/// several at a time; Source Control / Settings are singletons).
/// `None` on [`Navigation::screen`] means "no tab active" — the center shows
/// its empty state.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Screen {
    /// EXP-851: one BOARD's issue list, full width — the filter bar plus the
    /// grouped list that used to live in the rail's tool column. `board_id`
    /// is EMPTY for the dev route (`EXP_DEV_TOOL=board`), which means "the
    /// window's active board"; the render resolves it through
    /// [`board_for_screen`].
    BoardIssues { board_id: String },
    /// EXP-851: the trunk file tree beside the read-only viewer — one screen
    /// now that the tool column is gone.
    Files,
    /// EXP-851: the trunk's commit history beside its diff — one screen for
    /// the same reason as [`Screen::Files`].
    SourceControl,
    /// Full-page issue detail (`routes/.../issues/$issueIdentifier`).
    IssueDetail { issue_id: String },
    /// `routes/t/$ws/settings/` — team, device AND personal sections
    /// (EXP-238 folded the old Account screen into the settings nav).
    Settings,
    /// #EXP-2027 (sidebar-tree.json): one DEVICE's page, opened from its
    /// sidebar row under Devices: its accounts with their limits and the
    /// sessions running on it across teams; on THIS device also Tools,
    /// Coding CLIs, Worktrees and Sessions. `device_id` EMPTY = this device.
    /// Tab-less full-page mode (the Devices page is gone).
    Device { device_id: String },
    /// #EXP-2027: a device's SETTINGS page (the old Device settings dialog's
    /// body), opened from its row's hover gear and the page's Settings.
    DeviceSettings { device_id: String },
    /// #EXP-2171 (sidebar-menus.json `tabs.pages`): one REPOSITORY's page
    /// (repo-page.json; web `/t/$teamSlug/repos/$slug`) as a work tab,
    /// opened from its sidebar row.
    Repository { repository_id: String },
    /// #EXP-3001 (design-system-pages.json `routes`): the design systems of
    /// `team_id` (empty = the dev drive's team). Tab-less like a CI run.
    DesignSystems { team_id: String },
    /// #EXP-3001: one design system's page, a work tab (`tabs.pages`). `id`
    /// empty = the team's first (the dev drive).
    DesignSystem { id: String },
    /// #EXP-3001: that system's EDITOR, in the same tab.
    DesignSystemEditor { id: String },
    /// #EXP-2027: a team menu's New › Board | Agent | App: the creation
    /// PAGE of `kind` in `team_id` (never a dialog; New › Session is Home
    /// with the team as its Teams pick).
    NewItem { team_id: String, kind: NewItemKind },
    /// The Drafts page (EXP-878 — the New issue pages this user left with
    /// content in them). Tab-less full-page mode like Devices, opened from
    /// the rail's conditional Drafts entry; context-free, so it lends no list
    /// to the page it reopens.
    Drafts,
    /// #FEED-191 (needs-you.json `route`): every plan, question and PR ready to
    /// merge waiting on the viewer. Tab-less full-page mode like Drafts, opened
    /// from the rail's conditional entry.
    NeedsYou,
    /// EXP-1170: the NEW ISSUE page — the issue detail in DRAFT mode
    /// ([`crate::issue_draft_screen`]). There is no create dialog any more:
    /// every "New issue" opener mints `draft_id` at click time
    /// (`api::issue_drafts::new_draft_id`) and navigates here; the Drafts
    /// page's rows reopen a saved one under its own id. `board_id` EMPTY =
    /// the window's active board (the [`Screen::BoardIssues`] sentinel);
    /// `status_id` presets the status chip. Tab-less: it carries the list it
    /// was opened from (a board keeps its rows beside it) and lends none.
    IssueDraft {
        draft_id: String,
        board_id: String,
        status_id: Option<String>,
    },
    /// HOME (EXP-1294, was the Chat/Agent page): the composer column — one
    /// centred prompt box over its launch pickers. Tab-less full-page mode
    /// like Devices; a send lands on the new chat ([`Screen::Chat`]).
    Home,
    /// EXP-1294: the Chats page — the active team's chats in the bands
    /// Needs you / Running / Recent (`domain::session_tree::partition_chats`).
    /// Tab-less full-page mode like Devices.
    Chats,
    /// VAPP-242 (apps.json THE RUN VIEW): one app RUNNING full screen
    /// ([`crate::app_screen::AppScreenView::run`], web `apps/$appSlug`): the
    /// PUBLISHED package through the preview's host, no header of its own.
    /// A sidebar app row, an `appScreen` link (dev `run:<slug>`). `app` = the
    /// `apps` row id or a slug of the active team. Tab-less full-page mode
    /// like Chats (EXP-1650's Apps page is gone).
    AppRun { app: String },
    /// VAPP-110: one app's EDITOR ([`crate::app_screen`], web
    /// `app-editor/$appSlug`): the member's editor session beside the live preview.
    /// `app` = the `apps` row id, or a slug of the active team (the dev route
    /// `app:<slug>`).
    /// Tab-less full-page mode: leaving it ENDS the live editor session.
    App { app: String },
    /// EXP-1294: one chat — a ROOT `sessions` row of kind `thread` (the wire kind)
    /// ([`crate::session_chat`]). A detail tab; the sessions of its tree open
    /// INSIDE that tab ([`Screen::Session`]), never beside it.
    Chat { session_id: String },
    /// EXP-1294: one session of a tree (the raw transcript,
    /// [`crate::session_screen`]), opened from its card. It shares its ROOT's
    /// tab: the tab rebinds to it and Back returns to the chat.
    Session { session_id: String },
    /// EXP-1294 / NEW-6: one agent's page ([`crate::agent_screen`]): the id
    /// is the `agents` row (a legacy conversation session id still resolves,
    /// [`crate::agent_screen::resolve_agent_id`]); it shows the caller's own
    /// conversation with the agent. A detail tab chipped with the agent's
    /// tinted icon and name.
    Agent { agent_id: String },
    /// One PTY terminal of this window's `TerminalManager` (EXP-769): a plain
    /// shell or an agent login, never a coding run (EXP-773). The
    /// terminal used to live in a sliding bottom dock; it renders FULLSCREEN
    /// in the center now, like every other screen, and its tab sits in the
    /// one tab strip with every other tab.
    /// Keyed by the manager's stable [`terminal::TabId`] — never persisted
    /// (EXP-301: nothing terminal-side survives a relaunch).
    Terminal { tab: terminal::TabId },
    /// VAPP-90 (DEV-ONLY): the Exponential UI kitchen sink — the core
    /// catalog's fixture painted by the SDK's gpui painter
    /// ([`crate::exponential_ui_screen`]), the desktop twin of the web route
    /// `/exponential-ui-kitchen-sink` (view `exponential-ui-kitchen-sink`).
    /// Tab-less full-page mode like Devices; reachable only through
    /// `EXP_DEV_SCREEN=exponential-ui-kitchen-sink`, never from the rail.
    ExponentialUiKitchenSink,
    /// VAPP-93 (DEV-ONLY): one entry of the site's specimens fixture
    /// (`packages/exponential-ui/fixtures/specimens.json`) painted alone
    /// ([`crate::exponential_ui_screen::ExponentialUiSpecimen`]). `id` = the
    /// specimen id = its view-catalog id; reachable only through
    /// `EXP_DEV_SCREEN=<id>`.
    ExponentialUiSpecimen { id: String },
    /// EXP-1259 (DEV-ONLY): one specimen ([`crate::specimens::entries`])
    /// drawn full-window, for the views whose states never show together in
    /// the app (`feedback-states`). `id` = the entry id; reachable only
    /// through `EXP_DEV_SCREEN=specimen:<id>`.
    Specimen { id: String },
    /// #EXP-1804 (ci-run.json): one run of our own CI — the in-app target
    /// of every check's `details_url` (`/t/<team>/ci/<runId>?job=<jobId>`,
    /// [`crate::ci_run::CiRunView`]). `job` = the job asked for. Tab-less
    /// full-page mode like Devices.
    CiRun { run_id: String, job: Option<String> },
    /// #EXP-2583 (board-flow.json): a board's Flow page, the board `…`'s
    /// Flow ([`crate::board_flow::BoardFlowView`]). Tab-less full page like
    /// a CI run.
    BoardFlow { board_id: String },
    /// #EXP-2172 (ci-page.json): THE CI page ([`crate::ci_page::CiPageView`]),
    /// the sidebar's root row after Devices, across every member team. A
    /// work-tab page like Chats and Drafts.
    Ci,
}

impl Screen {
    /// Whether the screen can be undocked into its own native window
    /// (EXP-65). Content screens only — Settings is app-config
    /// singletons with near-zero value as standalone windows.
    /// EXP-746 keeps [`Screen::Session`] OUT: an undocked window builds a
    /// FRESH view (`screens::build_screen_content`), and a second view over a
    /// live local run would mean a second engine handle for one agent.
    /// [`Screen::Terminal`] is out too — a terminal pops out through its OWN
    /// path (`undock::open_undocked_terminal_tab`, the manager keeps the tab),
    /// offered from the session bar chip's context menu.
    pub(crate) fn undockable(&self) -> bool {
        matches!(self, Screen::IssueDetail { .. })
    }

    /// EXP-288: whether the screen is a DETAIL view — the only kind that
    /// gets a tab chip. Settings is a tab-less full-screen mode (leave via
    /// the settings nav's back button, or by clicking any open tab); Source
    /// Control's diff and the file viewer are TOOL-DEFAULT center content,
    /// never tabs; Home, Chats and Devices are tab-less pages.
    /// EXP-1294: a chat, a session of its tree (sharing the chat's tab)
    /// and an agent's channel are detail tabs. EXP-769: so is a PTY terminal
    /// (one strip with every other tab).
    pub(crate) fn is_detail(&self) -> bool {
        matches!(
            self,
            Screen::IssueDetail { .. }
                | Screen::Session { .. }
                | Screen::Chat { .. }
                | Screen::Agent { .. }
                | Screen::Terminal { .. }
        )
    }

    /// #EXP-2124 (sidebar-menus.json `tabs.pages`): a PAGE that is a tab
    /// too: Home (the new session tab), Needs you, Chats, Drafts, a device,
    /// a board, an app (its run view and its editor share the one tab), a
    /// team's design systems, a design system (its page and its editor too).
    pub(crate) fn is_tab_page(&self) -> bool {
        matches!(
            self,
            Screen::Home
                | Screen::NeedsYou
                | Screen::Chats
                | Screen::Drafts
                | Screen::Ci
                | Screen::Device { .. }
                | Screen::Repository { .. }
                | Screen::BoardIssues { .. }
                | Screen::AppRun { .. }
                | Screen::App { .. }
                | Screen::DesignSystems { .. }
                | Screen::DesignSystem { .. }
                | Screen::DesignSystemEditor { .. }
        )
    }

    /// #EXP-2124: whether visiting the screen opens (or activates) its tab:
    /// a detail ([`Self::is_detail`]) or a page ([`Self::is_tab_page`]).
    pub(crate) fn holds_tab(&self) -> bool {
        self.is_detail() || self.is_tab_page()
    }
}

/// EXP-288: which sidebar entry a detail tab was opened from — clicking the
/// tab re-selects that entry (and its board, for the board-scoped list) so
/// the sidebar always shows the list the tab came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabOrigin {
    pub tool: crate::sidebar::ToolWindow,
    /// The origin board when `tool == BoardIssues` (boards share one tool
    /// window; the board id disambiguates which list to restore).
    pub board_id: Option<String>,
}

impl TabOrigin {
    /// EXP-890: whether this origin names `screen` ITSELF — a page
    /// carrying its own sessions list. That list would sit twice (column and
    /// centre) behind a back row that goes nowhere, so it is never carried.
    pub(crate) fn is_list_of(&self, screen: &Screen) -> bool {
        self.tool.origin_screen(self.board_id.clone()) == *screen
    }
}

/// The pending origin marker a navigation leaves for the screens panel:
/// `Derive` = no named list, which is right for every in-app click path;
/// `Explicit` = the caller
/// knows the list itself (a deep link, an OS notification, the create
/// dialog — nothing on screen names it).
pub(crate) enum PendingOrigin {
    Derive,
    Explicit(TabOrigin),
    /// EXP-851: opened from the RAIL (a pinned row, a Sessions row). The rail
    /// is not a list, so the detail gets none — whatever screen happened to be
    /// up before must not lend it one.
    Rail,
    /// EXP-923: opened from the rail's RUNNING section. Like [`Self::Rail`]
    /// (no list), and additionally NO TAB: a live run is reachable from the
    /// sidebar for as long as it runs, so a chip for it would be a second
    /// copy of the same row that the run's end then leaves behind.
    LiveRail,
}

/// How many session links a window remembers ([`Navigation::session_back`]);
/// web's `BACK_STACK_CAP`.
const SESSION_LINKS_CAP: usize = 10;

/// EXP-1294: the screen a `sessions` row opens as — a chat root its
/// chat, an agent root its channel, any other session (and a row that has
/// not synced yet) its session view, which shares its root's tab.
pub(crate) fn session_screen_for(session_id: &str, cx: &App) -> Screen {
    let viewer = crate::queries::active_account(cx).map(|account| account.user_id);
    session_screen_with(
        session_id,
        |id| crate::session_data::session(id, cx),
        viewer.as_deref(),
        |root| crate::session_data::is_group_chat_root(root, cx),
    )
}

/// The pure core of [`session_screen_for`]: #EXP-1456 / S-3
/// [`domain::inbox_route::session_target`] (inbox-route.json) read off the
/// row and its ROOT (`agent_id` + `user_id` are the root's). Only the
/// viewer's OWN agent conversation opens the agent's page; a chat child
/// opens as its session view (which shares its root's tab); a row (or
/// root) that has not synced opens the session route's not-found state.
pub(crate) fn session_screen_with(
    session_id: &str,
    lookup: impl Fn(&str) -> Option<domain::rows::SessionRow>,
    viewer_id: Option<&str>,
    group_chat: impl Fn(&domain::rows::SessionRow) -> bool,
) -> Screen {
    use domain::inbox_route::{session_target, SessionTarget};
    let fallback = || Screen::Session {
        session_id: session_id.to_string(),
    };
    let Some(row) = lookup(session_id) else {
        return fallback();
    };
    let root_id = row.root_id_or_self().to_string();
    let root = if root_id == row.id { Some(row.clone()) } else { lookup(&root_id) };
    let Some(root) = root else {
        return fallback();
    };
    match session_target(
        &row.id,
        Some(&root_id),
        root.agent_id.as_deref(),
        root.user_id.as_deref(),
        viewer_id,
        group_chat(&root),
    ) {
        SessionTarget::Agent { agent_id } => Screen::Agent { agent_id },
        SessionTarget::Chat {
            chat_id,
            session_id: None,
        } => Screen::Chat { session_id: chat_id },
        SessionTarget::Chat {
            session_id: Some(session_id),
            ..
        }
        | SessionTarget::Session { session_id } => Screen::Session { session_id },
    }
}

/// #FEED-191: a session link (a card's or an xref's open, S-3): opens
/// `session_id` as its screen, pushed on the history, and the screen it opens
/// wears the Back to this one. A session of the chat on show opens in place
/// and wears none: its strip returns.
pub(crate) fn open_session_link(session_id: &str, window: &Window, cx: &mut App) {
    let screen = session_screen_for(session_id, cx);
    let here_chat = |here: &Screen, cx: &App| match here {
        Screen::Chat { session_id } | Screen::Session { session_id } => crate::screens::in_place_root(session_id, cx),
        _ => None,
    };
    if let Some(nav) = nav_for_window_readonly(window, cx) {
        let here = nav.read(cx).screen.clone();
        let target_chat = crate::screens::in_place_root(session_id, cx);
        if let Some(here) = here.filter(|here| target_chat.is_none() || here_chat(here, cx) != target_chat) {
            let to = screen.clone();
            nav.update(cx, |nav, _| nav.note_session_link(here, to));
        }
    }
    navigate(window, cx, screen);
}

/// [`Navigation::session_back`] of this window.
pub(crate) fn session_back_screen(window: &Window, cx: &App) -> Option<Screen> {
    nav_for_window_readonly(window, cx)?.read(cx).session_back().cloned()
}

/// [`Navigation::can_go_back`] of this window.
pub(crate) fn window_can_go_back(window: &Window, cx: &App) -> bool {
    nav_for_window_readonly(window, cx).is_some_and(|nav| nav.read(cx).can_go_back())
}

/// Go to `screen` the way BACK goes there: when it is already the top of the
/// back stack this is a plain [`go_back`] (the history pops, the forward stack
/// gets the screen we left), otherwise a normal navigation to it. Used by the
/// session screen's Back, which aims at an ORIGIN rather than at history.
pub(crate) fn go_back_to(window: &Window, cx: &mut App, screen: Screen) {
    let previous_matches = nav_for_window_readonly(window, cx)
        .map(|nav| nav.read(cx).previous_screen() == Some(&screen))
        .unwrap_or(false);
    if previous_matches {
        go_back(window, cx);
    } else {
        navigate(window, cx, screen);
    }
}

/// Human title for a screen — the center tab label, and the undocked
/// window's header/title (EXP-65). Issue tabs show the synced issue TITLE
/// (EXP-288 — "the tabs [carry] our issue names, not only the shortcode"),
/// degrading to the identifier while the title is blank and to a generic
/// label for unknown ids.
pub(crate) fn screen_title(screen: &Screen, cx: &App) -> gpui::SharedString {
    match screen {
        Screen::IssueDetail { issue_id } => Store::global(cx)
            .collections()
            .issues
            .read(cx)
            .get(issue_id)
            .map(issue_tab_title)
            .unwrap_or_else(|| "Issue".into()),
        Screen::Settings => "Settings".into(),
        Screen::Session { session_id } => session_tab_title(session_id, cx),
        // EXP-1294: the chat's title (the fixture's `untitled` while the
        // root syncs).
        Screen::Chat { session_id } => chat_tab_title(session_id, cx),
        // EXP-1294: the agent's name.
        Screen::Agent { agent_id } => agent_tab_title(agent_id, cx),
        // EXP-769: the manager's live tab title (OSC-updated), looked up
        // across this process's windows — a tab id is process-unique.
        Screen::Terminal { tab } => crate::session_bar::terminal_tab_title(*tab, cx)
            .unwrap_or_else(|| "Terminal".into()),
        // EXP-851: the list screens name themselves — a board by its synced
        // name (the rail entry's label), the rest by the rail entry's word.
        Screen::BoardIssues { board_id } => Store::global(cx)
            .collections()
            .boards
            .read(cx)
            .get(board_id)
            .map(|board| gpui::SharedString::from(board.name.clone()))
            .unwrap_or_else(|| "Board".into()),
        Screen::Files => "Files".into(),
        Screen::SourceControl => "Source Control".into(),
        Screen::Device { device_id } => crate::device_page::device_title(device_id, cx),
        Screen::DeviceSettings { .. } => domain::sidebar_tree::sidebar_tree_copy().device_settings.clone().into(),
        Screen::Repository { repository_id } => Store::global(cx)
            .collections()
            .repository(repository_id, cx)
            .map(|repo| gpui::SharedString::from(domain::sidebar_tree::repository_name(&repo.full_name).to_string()))
            .unwrap_or_else(|| domain::sidebar_tree::sidebar_tree_copy().repository.clone().into()),
        Screen::DesignSystems { .. } => domain::design_systems::copy("/title").into(),
        Screen::DesignSystem { id } | Screen::DesignSystemEditor { id } => crate::settings::design_systems::system_title(id, cx),
        Screen::NewItem { kind, .. } => crate::new_item_page::new_item_title(*kind).into(),
        Screen::Drafts => "Drafts".into(),
        Screen::Ci => domain::ci_page::copy("title").into(),
        Screen::NeedsYou => domain::needs_you::NEEDS_YOU.copy.entry.clone().into(),
        // EXP-1170: the draft page names itself by the contract's header.
        Screen::IssueDraft { .. } => domain::issue_draft::HEADER.into(),
        Screen::Home => "Home".into(),
        Screen::Chats => domain::session_tree::CHATS_LIST.copy.title.clone().into(),
        Screen::AppRun { app } => crate::app_screen::app_tab_title(app, cx),
        Screen::ExponentialUiKitchenSink => "genUI".into(),
        Screen::App { app } => crate::app_screen::app_tab_title(app, cx),
        Screen::ExponentialUiSpecimen { .. } => "genUI".into(),
        Screen::Specimen { .. } => "Specimen".into(),
        Screen::CiRun { run_id, .. } => Store::global(cx)
            .collections()
            .ci_runs
            .read(cx)
            .get(run_id)
            .and_then(|run| run.number)
            .map(|number| gpui::SharedString::from(domain::ci_run::run_title(number)))
            .unwrap_or_else(|| "CI".into()),
        Screen::BoardFlow { .. } => domain::board_flow::TITLE.into(),
    }
}

/// An issue's tab label: the title, or the identifier while the title is
/// blank (EXP-288). The chip's own `max_w` + truncation handles long titles.
fn issue_tab_title(issue: &domain::rows::Issue) -> gpui::SharedString {
    let title = issue.title.trim();
    if title.is_empty() {
        gpui::SharedString::from(issue.identifier.clone())
    } else {
        gpui::SharedString::from(title.to_string())
    }
}

/// EXP-1294: a chat tab's label — `domain::session_title` (EXP-1341)
/// over the synced root (`ui::session_data`), the fixture's `untitled` while
/// the root syncs. A tab is chrome, so it never renders a transient string.
fn chat_tab_title(root_id: &str, cx: &App) -> gpui::SharedString {
    Store::try_global(cx)
        .and_then(|_| crate::session_data::session_title_of(root_id, cx))
        .unwrap_or_else(|| domain::session_tree::SESSION_CHAT.copy.untitled.clone())
        .into()
}

/// EXP-1294: a session's label. A session of a chat shares its ROOT's tab
/// (the work tab is a chat row, chat-list.json), so it reads the
/// CHAT's title like web's chat tab (EXP-1676: never the child's own);
/// any other session (no chat root) its own title (EXP-1341,
/// `domain::session_title`), the fixture's `untitled` while the row syncs.
fn session_tab_title(session_id: &str, cx: &App) -> gpui::SharedString {
    let titled = crate::screens::in_place_root(session_id, cx).unwrap_or_else(|| session_id.to_string());
    chat_tab_title(&titled, cx)
}

/// EXP-1294: an agent page's label — the `agents` row's name, `Agent` while
/// it syncs (or carries none).
fn agent_tab_title(agent_id: &str, cx: &App) -> gpui::SharedString {
    Store::try_global(cx)
        .and_then(|_| {
            crate::session_data::agent_def(&crate::agent_screen::resolve_agent_id(agent_id, cx), cx)
        })
        .and_then(|row| row.name)
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .map(gpui::SharedString::from)
        .unwrap_or_else(|| "Agent".into())
}

/// EXP-825: what a play button hands Home's composer — the desktop twin of
/// the web `/t/$teamSlug/agent` search params (`issues`, `device`, `text`)
/// and the mobile `AgentComposerSeed`. Consumed ONCE by `ChatScreenView`
/// ([`take_pending_chat_seed`]); every field is optional.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChatSeed {
    /// Issues to link to the new chat.
    pub(crate) issue_ids: Vec<String>,
    /// The machine to preselect in the Device pick (the `?device=` deep
    /// link — EXP-909 retired the machines row's ▶).
    pub(crate) device_id: Option<String>,
    /// Text inserted into an EMPTY draft (a suggestion's brief).
    pub(crate) text: Option<String>,
    /// #EXP-2027: a team menu's New › Session: the composer's Teams pick.
    pub(crate) team_id: Option<String>,
    /// #EXP-2171: a repository row's New chat in this repository: the
    /// composer's repository pick (coding-readiness.json `chatRepo`).
    pub(crate) repository_id: Option<String>,
    /// #EXP-2696 (new-composer.json): the tab the opener seeds (`issue`,
    /// `agent:<id>`, `device:<id>`); `None` = the composer's own pick.
    pub(crate) tab: Option<String>,
    /// #EXP-2696: a New issue opener's board (the Issue tab's team > board).
    pub(crate) board_id: Option<String>,
    /// #EXP-2696: a board column's New issue: its status row.
    pub(crate) status_id: Option<String>,
}

impl ChatSeed {
    /// #EXP-2696: a New issue opener: the Issue tab on `board_id`.
    pub(crate) fn new_issue(board_id: Option<String>) -> Self {
        Self { tab: Some(domain::new_composer::ISSUE_TAB.to_string()), board_id, ..Default::default() }
    }

    /// A seed naming only `issue_ids`.
    pub(crate) fn issues(issue_ids: Vec<String>) -> Self {
        Self {
            issue_ids,
            ..Default::default()
        }
    }

    /// EXP-1037 — the ONE rule that decides where this seed opens (×4): a
    /// seed carrying a SUBJECT (issues) opens the composer
    /// PREFILLED in a dialog, so the thing you pressed ▶ on is visibly one
    /// confirm away; a subject-less seed (the rail's Home entry) opens the
    /// Home SCREEN, where the composer is the page.
    pub(crate) fn has_subject(&self) -> bool {
        !self.issue_ids.is_empty() || self.tab.is_some()
    }
}

/// EXP-1212: a navigation the New issue page HELD, replayed verbatim (the same
/// call, now unheld) once its leave dialog is answered.
pub(crate) type HeldNavigation = Box<dyn FnOnce(&mut Window, &mut App)>;

/// EXP-1212: the New issue page's hold on its window's navigation
/// (`issue_draft_screen`, installed once per window). `armed` = the page is up
/// with a draft that has content (a Cell: the hold must never read the page's
/// entity, a navigation can run inside its update); `hold` takes the draft id
/// the page shows plus the held navigation, and asks the leave question —
/// EXP-1272: or, for a REOPENED draft, runs its Save draft at once (save,
/// then replay; a failed save stays), so the hold arms for both.
#[derive(Clone)]
pub(crate) struct LeaveGuard {
    pub armed: Rc<Cell<bool>>,
    pub hold: Rc<dyn Fn(&Window, &mut App, String, HeldNavigation)>,
}

/// EXP-1212 (R6): the navigations ONE leave question is about, in order.
/// Every move made while the question is pending APPENDS (one dialog for the
/// whole sequence); a leaving answer replays them all in order, exactly once;
/// a dismiss, a failed answer or the page going away clears them. Keyed by
/// the draft the question was about (an answer for another draft takes
/// nothing) and by the question's `ask` number (a stale dialog's dismiss
/// never clears a newer question). Pure, so it is unit-tested as data.
pub(crate) struct LeaveQueue<T> {
    draft_id: Option<String>,
    items: Vec<T>,
    /// The open question's number; `None` = none open (not yet asked, or
    /// answered and settling — a Keep waiting on its save).
    asking: Option<u64>,
    next_ask: u64,
}

impl<T> Default for LeaveQueue<T> {
    fn default() -> Self {
        Self {
            draft_id: None,
            items: Vec::new(),
            asking: None,
            next_ask: 0,
        }
    }
}

impl<T> LeaveQueue<T> {
    /// Hold `item` for `draft_id`. `true` = the FIRST held move, the caller
    /// must ask; `false` = a question is already pending, it rides along.
    /// A different draft's leftovers are dropped first.
    pub(crate) fn hold(&mut self, draft_id: &str, item: T) -> bool {
        if self.draft_id.as_deref() != Some(draft_id) {
            self.clear();
            self.draft_id = Some(draft_id.to_string());
        }
        self.items.push(item);
        self.items.len() == 1
    }

    /// Whether anything is held for `draft_id`.
    pub(crate) fn holds_for(&self, draft_id: &str) -> bool {
        !self.items.is_empty() && self.draft_id.as_deref() == Some(draft_id)
    }

    /// The question opened: its number (for [`Self::answer`] / [`Self::dismiss`]).
    pub(crate) fn ask(&mut self) -> u64 {
        self.next_ask += 1;
        self.asking = Some(self.next_ask);
        self.next_ask
    }

    /// Question `ask` about `draft_id` was answered: it is closed (its window's
    /// dismiss is a no-op now). `false` = a stale answer (another draft, or a
    /// question that is no longer the open one): nothing changes.
    pub(crate) fn answer(&mut self, draft_id: &str, ask: u64) -> bool {
        if self.asking != Some(ask) || self.draft_id.as_deref() != Some(draft_id) {
            return false;
        }
        self.asking = None;
        true
    }

    /// Everything held for `draft_id`, in order, emptied (replayed once).
    /// Another draft's moves stay put.
    pub(crate) fn take(&mut self, draft_id: &str) -> Vec<T> {
        if self.draft_id.as_deref() != Some(draft_id) {
            return Vec::new();
        }
        self.asking = None;
        std::mem::take(&mut self.items)
    }

    /// Question `ask`'s window closed: unanswered (Esc / ✕), the page stays
    /// and nothing held is ever replayed.
    pub(crate) fn dismiss(&mut self, ask: u64) {
        if self.asking == Some(ask) {
            self.clear();
        }
    }

    /// Drop everything (stay): a failed answer, the page went away.
    pub(crate) fn clear(&mut self) {
        self.items.clear();
        self.asking = None;
    }
}

/// EXP-1212: whether a navigation from `current` to `target` must be held —
/// the pure rule behind [`leave_hold`]. Only an ARMED draft page holds, and
/// re-navigating to the very screen it shows is not leaving. `target` `None`
/// = a screen the caller cannot name yet (Back, Forward, a team switch) or
/// the cleared center: always somewhere else.
pub(crate) fn holds_leave(armed: bool, current: Option<&Screen>, target: Option<&Screen>) -> bool {
    armed && matches!(current, Some(Screen::IssueDraft { .. })) && target != current
}

/// Per-window navigation state. Mutate through [`navigate`] /
/// [`go_back`] so observers fire consistently.
pub struct Navigation {
    /// #FEED-191: the rail header's Inbox popover is up.
    pub(crate) inbox_open: bool,
    /// #EXP-2027 (sidebar-tree.json): there is NO active team: a screen's
    /// team is derived from what it shows ([`screen_team_id`]). Settings is
    /// the one screen that names its team from outside: the team whose
    /// settings are open (a team menu › Settings); `None` = the member's
    /// personal settings (the gear next to their name).
    pub settings_team: Option<String>,
    /// #EXP-2549 (settings-nav.json `dialog`): Settings is a MODAL DIALOG
    /// over whatever this window shows (never a screen): up or not. Every
    /// way into Settings (`Screen::Settings`, `Screen::DeviceSettings`, the
    /// gear, a team menu, a link) raises it ([`open_settings_dialog`]).
    pub(crate) settings_open: bool,
    /// #EXP-2549: the dialog was up this app run (the gear reopens it on the
    /// page last open; before that on Account).
    pub(crate) settings_visited: bool,
    screen: Option<Screen>,
    back_stack: Vec<Screen>,
    /// EXP-818: what [`go_back`] left, so [`go_forward`] (the mouse's
    /// forward button, `cmd-]`) can re-enter it. Cleared by every REAL
    /// navigation — the browser rule.
    forward_stack: Vec<Screen>,
    /// #FEED-191 (chats.json THE WAY BACK): the session links this window
    /// followed (`from`, `to`): the screen a link opened wears the Back
    /// ([`Navigation::session_back`]). The newest [`SESSION_LINKS_CAP`] kept.
    session_links: Vec<(Screen, Screen)>,
    /// The explicitly selected board (the top-bar picker) — the primary
    /// scope for [`active_board_id`] so board-scoped surfaces stay populated
    /// on every screen (the IDE's trunk surfaces follow `repo_picks`).
    last_board_id: Option<String>,
    /// EXP-1133: the repository the IDE surfaces (Files, Source Control,
    /// trunk sync, the `+` shell) show, PER TEAM (team id → repository id).
    /// An explicit pick from the shared repo picker — never derived from the
    /// active board, so browsing boards can't flip the trunk underneath.
    /// Persisted (`lastRepoByTeam`); resolution + fallback live in
    /// [`crate::repo_resolver::RepoResolver::lookup_active`].
    repo_picks: HashMap<String, String>,
    /// EXP-288: the pending tab-origin marker the screens panel consumes
    /// when it opens/updates a tab for the navigated screen. Set by
    /// [`navigate`]/[`navigate_from`]; cleared by
    /// [`set_screen`]/[`go_back`]/[`switch_team`] so tab activation never
    /// rewrites a tab's remembered origin.
    pending_origin: Option<PendingOrigin>,
    /// EXP-825: the composer preselection the next `Screen::Home` render
    /// consumes ([`take_pending_chat_seed`]). Set by [`navigate_to_chat`];
    /// cleared wherever `pending_origin` is, so a tab click or go-back never
    /// replays a stale seed.
    pending_chat_seed: Option<ChatSeed>,
    /// EXP-1212: the New issue page's hold ([`LeaveGuard`]); every screen
    /// change in this module asks [`leave_hold`] first.
    leave_guard: Option<LeaveGuard>,
    /// #EXP-2124: the screen the last [`navigate_replace`] replaced (Home
    /// giving way to the chat it started: that chat takes the Home tab's
    /// place). Consumed by the screens panel ([`take_replaced_screen`]);
    /// every other screen change clears it.
    replaced: Option<Screen>,
}

impl Navigation {
    /// #EDE-359: eDE's System Settings pages' navigation (no window): its
    /// settings are open, on the fallback team until one is picked.
    pub(crate) fn headless_settings() -> Self {
        let mut nav = Self::new();
        nav.settings_open = true;
        nav
    }

    fn new() -> Self {
        let screen = std::env::var("EXP_DEV_SCREEN")
            .ok()
            .as_deref()
            .and_then(parse_dev_screen)
            .or_else(legacy_tool_screen);
        // #EXP-3001: the captures' `settings` drive of the design systems
        // opens their own pages.
        let moved = std::env::var("EXP_DEV_SETTINGS").ok().as_deref().and_then(dev_design_system_screen);
        let screen = match (screen, moved) {
            (Some(Screen::Settings), Some(moved)) => Some(moved),
            (screen, _) => screen,
        };
        // #EXP-2549: `EXP_DEV_SCREEN=settings` (the captures' `settings`
        // drive) = the Settings DIALOG up over the default screen.
        let settings_open = matches!(screen, Some(Screen::Settings));
        let screen = screen.filter(|screen| *screen != Screen::Settings);
        let pending_origin = None;
        Self {
            inbox_open: dev_inbox_open(),
            settings_open,
            settings_visited: settings_open,
            // DEV-ONLY (§11.4 headless verification, same family as
            // EXP_DEV_SERVER/EXP_DEV_BOARD): pre-select a team and/or
            // pre-route the first screen so gate screenshots can reach
            // surfaces without synthetic input. Unset in normal runs.
            settings_team: dev_team(),
            screen,
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            session_links: Vec::new(),
            // DEV-ONLY `EXP_DEV_BOARD_ID=<board uuid>` (EXP-642): pre-select
            // the board the first render opens — `EXP_DEV_BOARD=1` is the
            // (unrelated) debug-board switch, hence the `_ID` suffix. A blank
            // value is ignored. Never document for users.
            last_board_id: std::env::var("EXP_DEV_BOARD_ID")
                .ok()
                .map(|id| id.trim().to_string())
                .filter(|id| !id.is_empty()),
            repo_picks: HashMap::new(),
            pending_origin,
            pending_chat_seed: None,
            leave_guard: None,
            replaced: None,
        }
    }

    /// EXP-1133: the repository explicitly picked for `team_id`'s IDE
    /// surfaces, if any (the resolver validates it against the team's repos).
    pub(crate) fn picked_repo(&self, team_id: &str) -> Option<&str> {
        self.repo_picks.get(team_id).map(String::as_str)
    }

    /// EXP-818: the screen the current one was navigated FROM — the back
    /// stack's top. `None` on the first navigation.
    pub(crate) fn previous_screen(&self) -> Option<&Screen> {
        self.back_stack.last()
    }

    /// The current screen, `None` until first navigation (default applies).
    #[allow(dead_code)] // views read via `resolved_screen`; raw access for later steps
    pub fn screen(&self) -> Option<&Screen> {
        self.screen.as_ref()
    }

    /// Whether [`go_back`] has anywhere to go.
    pub fn can_go_back(&self) -> bool {
        !self.back_stack.is_empty()
    }

    /// #FEED-191: remember that a session link leads `from` → `to`.
    fn note_session_link(&mut self, from: Screen, to: Screen) {
        self.session_links.retain(|link| link.0 != from || link.1 != to);
        self.session_links.push((from, to));
        if self.session_links.len() > SESSION_LINKS_CAP {
            self.session_links.remove(0);
        }
    }

    /// #FEED-191 (chats.json THE WAY BACK): where the Back of the screen on
    /// show goes: the previous screen, when a session link led from it to this
    /// one. A screen reached any other way (the rail, a tab) wears none.
    pub(crate) fn session_back(&self) -> Option<&Screen> {
        let previous = self.previous_screen()?;
        let current = self.screen.as_ref()?;
        self.session_links
            .iter()
            .any(|(from, to)| from == previous && to == current)
            .then_some(previous)
    }

    /// Whether [`go_forward`] has anywhere to go.
    pub fn can_go_forward(&self) -> bool {
        !self.forward_stack.is_empty()
    }

    /// The pure rule behind [`purge_from_history`]: drop every entry
    /// matching `pred` from BOTH stacks. A screen that must not be
    /// re-enterable (a dismissed stale PR diff, a closed terminal) is
    /// reachable through go-forward exactly as through go-back, so purging
    /// only the back stack left the forward button re-entering it.
    /// Returns whether anything was dropped.
    fn purge_history(&mut self, pred: impl Fn(&Screen) -> bool) -> bool {
        let before = self.back_stack.len() + self.forward_stack.len();
        self.back_stack.retain(|screen| !pred(screen));
        self.forward_stack.retain(|screen| !pred(screen));
        self.back_stack.len() + self.forward_stack.len() != before
    }

    /// The pure rule behind [`go_back`]: pop the back stack, park the
    /// current screen for [`go_forward`]. `None` with nothing to go back to.
    fn step_back(&mut self) -> Option<Screen> {
        let previous = self.back_stack.pop()?;
        if let Some(current) = self.screen.take() {
            self.forward_stack.push(current);
        }
        self.screen = Some(previous.clone());
        self.pending_origin = None;
        self.pending_chat_seed = None;
        self.replaced = None;
        Some(previous)
    }

    /// The pure rule behind [`navigate_inner`]. `fallback` is the screen the
    /// window SHOWS while `screen` is still `None` (the default board list,
    /// materialized): it enters the back stack like a real screen, so
    /// [`derive_origin`] sees the board a row was picked from (EXP-870 — the
    /// first issue opened after launch used to open with no list beside it).
    fn advance(&mut self, screen: Screen, origin: PendingOrigin, fallback: Option<Screen>) {
        self.replaced = None;
        if self.screen.as_ref() == Some(&screen) {
            // Re-navigating to the already-active screen still refreshes the
            // tab's origin (dedupe keeps ONE tab; the LATEST origin wins).
            self.pending_origin = Some(origin);
            return;
        }
        if let Some(previous) = self.screen.take().or(fallback) {
            if previous != screen {
                self.back_stack.push(previous);
            }
        }
        self.screen = Some(screen);
        // A real navigation forks history: the forward stack is gone.
        self.forward_stack.clear();
        self.pending_origin = Some(origin);
    }

    /// EXP-1170: the pure rule behind [`navigate_replace`] — swap the CURRENT
    /// screen for `screen` without pushing it onto the back stack (a filed
    /// draft becomes its issue: Back from the issue skips the draft page).
    /// A real navigation all the same: the forward stack is gone.
    fn replace(&mut self, screen: Screen, origin: PendingOrigin) {
        // #EXP-2124: remembered for the tab strip (Home → its chat).
        self.replaced = self.screen.replace(screen);
        self.forward_stack.clear();
        self.pending_origin = Some(origin);
    }

    /// EXP-1170: the pure rule behind [`set_draft_board`] — every entry for
    /// `draft_id` (the current screen and both stacks) now names `board_id`.
    /// Returns whether anything changed.
    fn retarget_draft(&mut self, draft_id: &str, board_id: &str) -> bool {
        let mut changed = false;
        let entries = self
            .screen
            .iter_mut()
            .chain(self.back_stack.iter_mut())
            .chain(self.forward_stack.iter_mut());
        for screen in entries {
            if let Screen::IssueDraft {
                draft_id: id,
                board_id: board,
                ..
            } = screen
            {
                if id == draft_id && board != board_id {
                    *board = board_id.to_string();
                    changed = true;
                }
            }
        }
        changed
    }

    /// The pure rule behind [`go_forward`]: pop the forward stack, park the
    /// current screen for [`go_back`]. `None` with nothing forward.
    fn step_forward(&mut self) -> Option<Screen> {
        let next = self.forward_stack.pop()?;
        if let Some(current) = self.screen.take() {
            self.back_stack.push(current);
        }
        self.screen = Some(next.clone());
        self.pending_origin = None;
        self.pending_chat_seed = None;
        self.replaced = None;
        Some(next)
    }
}

/// DEV-ONLY `EXP_DEV_SCREEN` values: `settings` | `account` | `devices` |
/// `drafts` | `draft` (EXP-1170: a fresh New issue page, active board) |
/// `actions` | `action:<uuid>` (SLOP-2: one action's page) | `usage` |
/// `board-issues` | `inbox` | `inbox-my-issues` | `files` | `source-control`
/// (EXP-851 — the list screens the rail's tool windows became) | `home` |
/// `chats` | `apps` (EXP-1650) | `issue:<uuid>` | `chat:<uuid>` / `session:<uuid>` /
/// `agent:<uuid>` (EXP-1294: one `sessions` row — a chat root, any session
/// of a tree, an agent root) | `specimen:<entry id>` (EXP-1259: one dev-only
/// specimen, full-window) (anything else = no pre-route).
pub(crate) fn parse_dev_screen(spec: &str) -> Option<Screen> {
    if let Some(screen) = dev_design_system_screen(spec) {
        return Some(screen);
    }
    match spec {
        "settings" => Some(Screen::Settings),
        // EXP-238: Account merged into Settings — the dev value keeps working.
        "account" => Some(Screen::Settings),
        // #EXP-2027: the Devices page is gone: THIS device's page.
        "devices" | "device" => Some(Screen::Device { device_id: String::new() }),
        // EXP-878: the drafts list.
        "drafts" => Some(Screen::Drafts),
        // #EXP-2172: THE CI page.
        "ci" => Some(Screen::Ci),
        "needs-you" => Some(Screen::NeedsYou),
        // EXP-1170: a fresh New issue page on the window's active board.
        "draft" => Some(Screen::IssueDraft {
            draft_id: api::issue_drafts::new_draft_id(),
            board_id: String::new(),
            status_id: None,
        }),
        // EXP-818: Usage folded into Devices (its Accounts section); the old
        // dev value lands there.
        "usage" => Some(Screen::Device { device_id: String::new() }),
        "home" => Some(Screen::Home),
        // EXP-1294: the Chats page.
        "chats" => Some(Screen::Chats),
        // EXP-851: the four list screens the rail's tool windows became. A
        // board takes the window's ACTIVE board (the empty `board_id`
        // sentinel, resolved at render time) so `EXP_DEV_BOARD_ID` still
        // picks which one.
        "board-issues" | "board" | "issues" => Some(Screen::BoardIssues {
            board_id: String::new(),
        }),
        // #FEED-191: the Inbox is a popover over Home ([`dev_inbox_open`]); My
        // issues a pill on the active board ([`crate::board`]).
        "inbox" => Some(Screen::Home),
        "inbox-my-issues" | "my-issues" => Some(Screen::BoardIssues {
            board_id: String::new(),
        }),
        "files" => Some(Screen::Files),
        "source-control" => Some(Screen::SourceControl),
        // VAPP-90: the Exponential UI kitchen sink (view
        // `exponential-ui-kitchen-sink`), the painter's dev screen.
        "exponential-ui-kitchen-sink" | "exponential-ui" => Some(Screen::ExponentialUiKitchenSink),
        // VAPP-93: any id of the site's specimens fixture.
        id if crate::exponential_ui_screen::is_specimen_id(id) => {
            Some(Screen::ExponentialUiSpecimen { id: id.to_string() })
        }
        _ => {
            // #EXP-2583: a board's Flow page (view `board-flow`).
            if let Some(id) = spec.strip_prefix("board-flow:") {
                return Some(Screen::BoardFlow { board_id: id.to_string() });
            }
            if let Some(id) = spec.strip_prefix("issue:") {
                return Some(Screen::IssueDetail {
                    issue_id: id.to_string(),
                });
            }
            // EXP-1294: the three `sessions` rows a tab can show.
            if let Some(id) = spec.strip_prefix("chat:") {
                return Some(Screen::Chat {
                    session_id: id.to_string(),
                });
            }
            if let Some(id) = spec.strip_prefix("session:") {
                return Some(Screen::Session {
                    session_id: id.to_string(),
                });
            }
            // VAPP-110: one app's editor, by id or by slug. VAPP-177:
            // `app:<slug>:<tab>` opens it on that tab, VAPP-179
            // `app:<slug>:<tab>:<frame>` on that preview frame (the editor
            // reads both off the env itself: `app_screen::dev_tab`/`dev_frame`).
            if let Some(app) = spec.strip_prefix("app:") {
                let (app, _, _) = crate::app_screen::split_app_spec(app);
                return Some(Screen::App { app: app.to_string() });
            }
            // VAPP-242: one app's RUN VIEW, by id or by slug; `run:<slug>/<screen>`
            // opens it on that screen (the view reads it off the env itself:
            // `app_screen::dev_run_screen`).
            if let Some(app) = spec.strip_prefix("run:") {
                let (app, _) = crate::app_screen::split_run_spec(app);
                return Some(Screen::AppRun { app: app.to_string() });
            }
            if let Some(id) = spec.strip_prefix("agent:") {
                return Some(Screen::Agent {
                    agent_id: id.to_string(),
                });
            }
            // #EXP-2027: a device's page and settings page, a creation page.
            if let Some(id) = spec.strip_prefix("device-settings:") {
                return Some(Screen::DeviceSettings { device_id: id.to_string() });
            }
            if let Some(id) = spec.strip_prefix("repository:") {
                return Some(Screen::Repository { repository_id: id.to_string() });
            }
            if let Some(id) = spec.strip_prefix("device:") {
                return Some(Screen::Device { device_id: id.to_string() });
            }
            for (prefix, kind) in [("new-board:", NewItemKind::Board), ("new-agent:", NewItemKind::Agent), ("new-app:", NewItemKind::App), ("new-repository:", NewItemKind::Repository)] {
                if let Some(team_id) = spec.strip_prefix(prefix) {
                    return Some(Screen::NewItem { team_id: team_id.to_string(), kind });
                }
            }
            // EXP-1259: one dev-only specimen, full-window.
            if let Some(id) = spec.strip_prefix("specimen:") {
                return crate::specimens::entries::find(id)
                    .map(|entry| Screen::Specimen { id: entry.id.to_string() });
            }
            None
        }
    }
}

/// DEV-ONLY (#EXP-3001): `design-systems`, `design-system[:<id>]`,
/// `design-system-editor[:<id>]`.
fn dev_design_system_screen(spec: &str) -> Option<Screen> {
    let (kind, id) = spec.trim().split_once(':').unwrap_or((spec.trim(), ""));
    match kind {
        "design-systems" => Some(Screen::DesignSystems { team_id: id.to_string() }),
        "design-system" => Some(Screen::DesignSystem { id: id.to_string() }),
        "design-system-editor" => Some(Screen::DesignSystemEditor { id: id.to_string() }),
        _ => None,
    }
}

/// DEV-ONLY back-compat for capture runs (EXP-706/EXP-851): the rail's tool
/// windows ARE screens now, but the shots catalog drives them with
/// `EXP_DEV_TOOL`. Every legacy spelling maps onto its screen — only when
/// `EXP_DEV_SCREEN` picked nothing, which stays authoritative.
///
/// Pure over the spec so the whole table is a unit test.
pub(crate) fn dev_tool_screen(spec: &str) -> Option<Screen> {
    match spec.trim() {
        // #FEED-191: the Inbox popover over Home ([`dev_inbox_open`]).
        "inbox" => Some(Screen::Home),
        "board" | "board-issues" | "issues" | "my-issues" => Some(Screen::BoardIssues {
            board_id: String::new(),
        }),
        "files" => Some(Screen::Files),
        "source-control" => Some(Screen::SourceControl),
        // EXP-818: the Agent page, HOME since EXP-1294.
        "sessions" | "agent" => Some(Screen::Home),
        _ => None,
    }
}

/// DEV-ONLY (#FEED-191): a capture opens the Inbox popover on launch:
/// `EXP_DEV_TOOL=inbox`, `EXP_DEV_SCREEN=inbox` or `EXP_DEV_INBOX_OPEN=1`.
fn dev_inbox_open() -> bool {
    let named = |var: &str| std::env::var(var).ok().as_deref().map(str::trim) == Some("inbox");
    named("EXP_DEV_TOOL") || named("EXP_DEV_SCREEN") || std::env::var("EXP_DEV_INBOX_OPEN").is_ok()
}

/// The `EXP_DEV_TOOL` screen of the running process (see [`dev_tool_screen`]).
fn legacy_tool_screen() -> Option<Screen> {
    dev_tool_screen(std::env::var("EXP_DEV_TOOL").ok().as_deref()?)
}

/// Window-keyed registry of navigation entities.
#[derive(Default)]
struct NavRegistry {
    by_window: HashMap<WindowId, Entity<Navigation>>,
}

impl Global for NavRegistry {}

/// The window's navigation entity, created on first access. A fresh window
/// starts on the LAST team **and board** this install had active
/// (persisted in `settings.json`, EXP-116); ids that no longer sync fall back
/// via `screen_team_id` / `active_board_id` at query time.
pub fn nav_for_window(window: &Window, cx: &mut App) -> Entity<Navigation> {
    let window_id = window.window_handle().window_id();
    if let Some(existing) = cx
        .try_global::<NavRegistry>()
        .and_then(|registry| registry.by_window.get(&window_id).cloned())
    {
        return existing;
    }
    let nav = cx.new(|_| Navigation::new());
    let repo_picks = load_repo_picks(cx);
    if !repo_picks.is_empty() {
        nav.update(cx, |nav, _| nav.repo_picks = repo_picks);
    }
    // EXP-642: an EXP_DEV_BOARD_ID seed survives the persisted board.
    if nav.read(cx).last_board_id.is_none() {
        if let Some(last_board) = load_settings_string(cx, LAST_BOARD_KEY) {
            nav.update(cx, |nav, _| nav.last_board_id = Some(last_board));
        }
    }
    cx.default_global::<NavRegistry>()
        .by_window
        .insert(window_id, nav.clone());
    nav
}

/// Registry lookup by raw `WindowId` (EXP-65 undock: the undocked window
/// seeds its scope from the ORIGIN window's nav, which it only knows by id).
pub(crate) fn nav_for_window_id(window_id: WindowId, cx: &App) -> Option<Entity<Navigation>> {
    cx.try_global::<NavRegistry>()
        .and_then(|registry| registry.by_window.get(&window_id).cloned())
}

/// Seed a fresh window's navigation from a source window (EXP-65 undock):
/// copy the team/board/repo scope and pin the given screen so every
/// scope-resolving surface (`active_board_id`, the repo pick → `+` shell
/// cwd, Files, Source Control) sees the same context the tab had when it was
/// undocked. No-op scope copy when the source nav is already gone.
pub(crate) fn seed_window_scope(
    window: &Window,
    cx: &mut App,
    source: WindowId,
    screen: Screen,
) {
    let scope = nav_for_window_id(source, cx).map(|nav| {
        let nav = nav.read(cx);
        (nav.settings_team.clone(), nav.last_board_id.clone(), nav.repo_picks.clone())
    });
    let nav = nav_for_window(window, cx);
    nav.update(cx, |nav, cx| {
        if let Some((team_id, last_board_id, repo_picks)) = scope {
            nav.settings_team = team_id;
            nav.last_board_id = last_board_id;
            nav.repo_picks = repo_picks;
        }
        nav.screen = Some(screen);
        cx.notify();
    });
}

/// EXP-1037: copy a source window's TEAM/board scope onto this window's nav
/// WITHOUT pinning a screen — a dialog window renders no screen, it only has
/// to resolve the same team the button was pressed in (its own fresh nav
/// would otherwise fall back to the last persisted team).
pub(crate) fn seed_window_team(window: &Window, cx: &mut App, source: WindowId) {
    let scope = nav_for_window_id(source, cx).map(|nav| {
        let nav = nav.read(cx);
        (nav.settings_team.clone(), nav.last_board_id.clone(), nav.repo_picks.clone())
    });
    let Some((team_id, last_board_id, repo_picks)) = scope else {
        return;
    };
    let nav = nav_for_window(window, cx);
    nav.update(cx, |nav, cx| {
        nav.settings_team = team_id;
        nav.last_board_id = last_board_id;
        nav.repo_picks = repo_picks;
        cx.notify();
    });
}

/// Drop a closed window's entry (called from the `Shell` release hook —
/// entities die with the window; the registry must not leak handles).
pub fn remove_window(window_id: WindowId, cx: &mut App) {
    if let Some(registry) = cx.try_global::<NavRegistry>() {
        if registry.by_window.contains_key(&window_id) {
            cx.global_mut::<NavRegistry>().by_window.remove(&window_id);
        }
    }
}

/// EXP-1212: install the New issue page's hold on `window`'s navigation.
pub(crate) fn set_leave_guard(window: &Window, cx: &mut App, guard: LeaveGuard) {
    if let Some(nav) = nav_for_window_readonly(window, cx) {
        nav.update(cx, |nav, _| nav.leave_guard = Some(guard));
    }
}

/// EXP-1212: THE choke point. Every function here that changes the window's
/// screen asks this first; `Some(hold)` = the New issue page holds the move,
/// and the caller hands it a replay of itself and returns. Window close and
/// app quit never come through here (the autosave keeps the draft).
fn leave_hold(
    window: &Window,
    cx: &App,
    target: Option<&Screen>,
) -> Option<Rc<dyn Fn(&Window, &mut App, HeldNavigation)>> {
    let nav = nav_for_window_readonly(window, cx)?;
    let nav = nav.read(cx);
    let guard = nav.leave_guard.as_ref()?;
    if !holds_leave(guard.armed.get(), nav.screen.as_ref(), target) {
        return None;
    }
    let Some(Screen::IssueDraft { draft_id, .. }) = nav.screen.as_ref() else {
        return None;
    };
    let draft_id = draft_id.clone();
    let hold = guard.hold.clone();
    Some(Rc::new(move |window, cx, navigation| {
        hold(window, cx, draft_id.clone(), navigation)
    }))
}

/// EXP-1212 (R6): run a COMPOUND navigation (a team switch, then a board
/// scope, then a screen) as ONE held move: the New issue page holds the whole
/// sequence and replays it in order, so no half of it lands while the user
/// is still being asked (and a Stay leaves none of it behind). Unheld, `f`
/// just runs.
pub(crate) fn leave_held(
    window: &mut Window,
    cx: &mut App,
    target: Option<&Screen>,
    f: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    match leave_hold(window, cx, target) {
        Some(hold) => hold(window, cx, Box::new(f)),
        None => f(window, cx),
    }
}

/// Navigate the window to `screen`, pushing the previous screen onto the
/// back stack (no-op when already there). The screens panel captures the
/// tab's origin from the CURRENT rail tool + board (every sidebar-row click
/// path runs with its tool already active); use [`navigate_from`] where the
/// rail may point anywhere (deep links, OS notifications).
pub fn navigate(window: &Window, cx: &mut App, screen: Screen) {
    navigate_inner(window, cx, screen, PendingOrigin::Derive);
}

/// [`navigate`] with an EXPLICIT tab origin (EXP-288).
pub(crate) fn navigate_from(window: &Window, cx: &mut App, screen: Screen, origin: TabOrigin) {
    navigate_inner(window, cx, screen, PendingOrigin::Explicit(origin));
}

/// EXP-851: [`navigate`] from the RAIL — the detail opens with NO list beside
/// it, so the rail stays up. Every rail row that opens a detail (a pinned
/// issue or session) goes through here; without it a
/// click would inherit whatever list the main view happened to be showing.
pub(crate) fn navigate_from_rail(window: &Window, cx: &mut App, screen: Screen) {
    navigate_inner(window, cx, screen, PendingOrigin::Rail);
}

/// EXP-923: [`navigate_from_rail`] for the rail's RUNNING rows — no list AND
/// no tab. The screens panel honours the marker by reusing an existing tab if
/// the work already has one and opening none if it does not.
pub(crate) fn navigate_from_live_rail(window: &Window, cx: &mut App, screen: Screen) {
    navigate_inner(window, cx, screen, PendingOrigin::LiveRail);
}

/// Open an issue's detail LANDING FULLY SCOPED on its board (EXP-510): the
/// board becomes the window's active one, and the detail carries `origin`
/// EXPLICITLY — for the paths where nothing on screen names the list (an OS
/// notification pins the Inbox, a deep link pins nothing, EXP-1192). In-app
/// row clicks keep plain [`navigate`]: the EXP-851 breadcrumb reads the list
/// they came from.
pub(crate) fn open_issue_scoped(
    window: &mut Window,
    cx: &mut App,
    issue_id: String,
    board_id: String,
    origin: Option<TabOrigin>,
) {
    set_active_board(window, cx, board_id);
    let screen = Screen::IssueDetail { issue_id };
    match origin {
        Some(origin) => navigate_from(window, cx, screen, origin),
        None => navigate_from_rail(window, cx, screen),
    }
}

/// EXP-771: whether a navigation to `screen` must first look for an existing
/// UNDOCKED window (`undock::reveal_screen`) instead of opening a tab. Exactly
/// the [`Screen::undockable`] screens — no other kind can be living in one, so
/// asking the registry about them would always miss.
///
/// Split out as a pure predicate so the rule is testable without a window;
/// the reveal itself needs the app's window registry.
pub(crate) fn reveals_undocked_window(screen: &Screen) -> bool {
    screen.undockable()
}

/// EXP-781: a navigation raised inside an UNDOCKED window has nowhere to go.
///
/// That window mounts one fixed `AnyView` and no [`crate::screens::
/// ScreensPanel`], so writing the screen into its nav paints nothing — an
/// issue ref clicked in an undocked issue, or the prev/next switcher, just
/// looked dead. Forward to the shell the window was undocked from instead:
/// navigate THERE and raise it, the shape `undock::restore_tab_in_owner`
/// already uses.
///
/// `true` = handled, the caller must not touch this window's nav. A window
/// that HAS a panel takes the normal path, so this costs one registry lookup
/// per navigation in the common case.
/// The window a screen-less window's navigation belongs to: an undocked
/// screen's shell. It must hand a navigation on rather than write it to a
/// nav nothing renders. (EXP-1037's dialog windows were the other case; a
/// dialog is a layer of its window since EXP-1557.)
fn owner_window_for(window: &Window, cx: &App) -> Option<AnyWindowHandle> {
    let window_id = window.window_handle().window_id();
    crate::undock::owner_shell_for_window(window_id, cx)
}

/// EXP-1037 — the window a DEFERRED open should land in: this one, unless it
/// hosts no screens and may be gone by then (a composer dialog closes itself
/// the moment the start is away), in which case the window that owns it.
pub(crate) fn deferred_open_window(window: &Window, cx: &App) -> AnyWindowHandle {
    owner_window_for(window, cx).unwrap_or_else(|| window.window_handle())
}

/// EXP-1037 — run `f` (a toast, a result) in [`deferred_open_window`], on the
/// next tick. Always deferred: a cross-window `update` from inside a window's
/// own update silently no-ops, and the caller is always inside one.
pub(crate) fn defer_in_result_window(
    window: &Window,
    cx: &mut App,
    f: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    let target = deferred_open_window(window, cx);
    cx.defer(move |cx| {
        let _ = target.update(cx, |_, window, cx| f(window, cx));
    });
}

fn forward_to_owner_shell(window: &Window, cx: &mut App, screen: &Screen) -> bool {
    if crate::screens::screens_for_window(window, cx).is_some() {
        return false;
    }
    let Some(owner) = owner_window_for(window, cx) else {
        return false;
    };
    let screen = screen.clone();
    // Deferred: this runs from inside this window's update, and a
    // cross-window `update` from there silently no-ops.
    cx.defer(move |cx| {
        let _ = owner.update(cx, |_, window, cx| {
            navigate(window, cx, screen.clone());
            window.activate_window();
        });
    });
    true
}

/// #EXP-1732 (session-screen.json): an app's editor session IS the app's
/// screen, so the chat route of an app root opens the app editor.
/// #EXP-1849 (apps.json `agentSlot`): that root is also the member's chat
/// with the app's agent, so an app's agent (or its root) opening as an agent
/// opens the app instead: the app wins (`kindCases`).
fn app_editor_screen(screen: Screen, cx: &App) -> Screen {
    let app_of_agent = |agent_id: &str| -> Option<String> {
        let agent_id = crate::agent_screen::resolve_agent_id(agent_id, cx);
        let store = Store::try_global(cx)?;
        let apps = store.collections().apps.read(cx);
        apps.iter()
            .find(|app| app.deleted_at.is_none() && app.agent_id.as_deref() == Some(agent_id.as_str()))
            .map(|app| app.id.clone())
    };
    app_screen_of(screen, |id| crate::session_data::session(id, cx), app_of_agent)
}

/// The pure core of [`app_editor_screen`]: `app_of_agent` = the live app
/// whose agent the id (an agent's or its root's) is.
pub(crate) fn app_screen_of(
    screen: Screen,
    session: impl Fn(&str) -> Option<domain::rows::SessionRow>,
    app_of_agent: impl Fn(&str) -> Option<String>,
) -> Screen {
    let app = match &screen {
        Screen::Chat { session_id } | Screen::Session { session_id } => session(session_id)
            .filter(|row| row.is_root())
            .and_then(|row| row.app_id)
            .filter(|app_id| !app_id.is_empty()),
        Screen::Agent { agent_id } => session(agent_id)
            .filter(|row| row.is_root())
            .and_then(|row| row.app_id)
            .filter(|app_id| !app_id.is_empty())
            .or_else(|| app_of_agent(agent_id)),
        _ => None,
    };
    match app {
        Some(app) => Screen::App { app },
        None => screen,
    }
}

fn navigate_inner(window: &Window, cx: &mut App, screen: Screen, origin: PendingOrigin) {
    if settings_dialog_entry(window, cx, &screen) {
        return;
    }
    let screen = app_editor_screen(screen, cx);
    // #EDE-237: in eDE mode a page has a window of its own: focused when
    // one holds it, else opened (`ede_windows::route`).
    if crate::ede_windows::route(window, &screen, cx) {
        return;
    }
    // EXP-771: the screen may already have its own window (EXP-65 undock) —
    // then this is a REVEAL, not a navigation: bring that window forward and
    // leave this window's tab strip alone. Every tab-opening entry funnels
    // through here (issue list, search sheet, inbox, issue refs, deep links,
    // `screens::open_screen`), so the dedupe lives here rather than at each
    // call site.
    if reveals_undocked_window(&screen) && crate::undock::reveal_screen(&screen, cx) {
        return;
    }
    if forward_to_owner_shell(window, cx, &screen) {
        return;
    }
    // #EXP-2295 (session-screen.json DESKTOP WINDOWS): a chat another
    // window's tab shows is focused THERE, never opened twice.
    if crate::screens::reveal_chat_elsewhere(window, &screen, cx) {
        return;
    }
    if let Some(hold) = leave_hold(window, cx, Some(&screen)) {
        hold(
            window,
            cx,
            Box::new(move |window, cx| navigate_inner(window, cx, screen, origin)),
        );
        return;
    }
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    // EXP-870: with no explicit screen yet (a fresh window, a team switch,
    // the last tab closed) the window SHOWS the default screen (EXP-1192: the
    // Home) — read it BEFORE the update (re-entering the nav inside it
    // would double-borrow) so it enters history like any screen, and Back
    // from the first navigation returns there.
    let fallback = if nav.read(cx).screen.is_none() {
        resolved_screen(&nav, cx)
    } else {
        None
    };
    nav.update(cx, |nav, cx| {
        nav.advance(screen, origin, fallback);
        cx.notify();
    });
}

/// #EXP-2295 (session-screen.json DESKTOP WINDOWS): a fresh window (File ▸
/// New Window) never opens on a chat another window shows: it starts on the
/// default screen instead.
pub(crate) fn skip_chat_held_elsewhere(window: &Window, cx: &mut App) {
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    let Some(screen) = nav.read(cx).screen.clone() else {
        return;
    };
    if crate::screens::chat_window_elsewhere(window, &screen, cx).is_some() {
        nav.update(cx, |nav, cx| {
            nav.screen = None;
            cx.notify();
        });
    }
}

/// EXP-1170: [`navigate`] that REPLACES the current screen instead of
/// stacking on it (the filed draft → its issue detail). The list beside the
/// new screen derives from the back stack's top, the screen the replaced one
/// was opened from.
pub(crate) fn navigate_replace(window: &Window, cx: &mut App, screen: Screen) {
    navigate_replace_inner(window, cx, screen);
}

fn navigate_replace_inner(window: &Window, cx: &mut App, screen: Screen) {
    if settings_dialog_entry(window, cx, &screen) {
        return;
    }
    let screen = app_editor_screen(screen, cx);
    if forward_to_owner_shell(window, cx, &screen) {
        return;
    }
    if let Some(hold) = leave_hold(window, cx, Some(&screen)) {
        hold(
            window,
            cx,
            Box::new(move |window, cx| navigate_replace_inner(window, cx, screen)),
        );
        return;
    }
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    // #EXP-2124: a window that never navigated SHOWS its default (Home).
    let shown = resolved_screen(&nav, cx);
    nav.update(cx, |nav, cx| {
        nav.replace(screen, PendingOrigin::Derive);
        if nav.replaced.is_none() {
            nav.replaced = shown;
        }
        cx.notify();
    });
}

/// EXP-1170: the New issue page's board chip moved the draft to `board_id` —
/// the screen follows (so [`active_board_id`] does), in place: no history
/// entry, no origin change.
pub(crate) fn set_draft_board(window: &Window, cx: &mut App, draft_id: &str, board_id: &str) {
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    retarget_draft_board(&nav, draft_id, board_id, cx);
}

/// [`set_draft_board`] on a navigation the caller holds.
pub(crate) fn retarget_draft_board(nav: &Entity<Navigation>, draft_id: &str, board_id: &str, cx: &mut App) {
    nav.update(cx, |nav, cx| {
        if nav.retarget_draft(draft_id, board_id) {
            cx.notify();
        }
    });
}

/// EXP-825: open Home's composer with `seed` preselected — what
/// every play button does now (issue detail, the bulk bar, an action's Run,
/// a machine's ▶). The seed lands on the nav the composer
/// reads and the navigation itself is the ordinary [`navigate`] — EXP-851:
/// it no longer forces a list column, so a run started from a board's issue
/// keeps that board beside it all the way into the session.
///
/// An UNDOCKED window (an issue in its own window) mounts no screens panel,
/// so the seed goes to the shell it was undocked from and that window is
/// raised — the `forward_to_owner_shell` shape, only with the seed carried
/// along (writing it onto the undocked window's nav would lose it).
/// #EXP-2027 (sidebar-tree.json): a team menu's New › Session = Home's
/// composer with that team as its Teams pick.
pub fn open_home_in_team(window: &mut Window, cx: &mut App, team_id: String) {
    // #EXP-2696: THE New composer, floating, in that team.
    crate::composer_dialog::open_new(window, cx, ChatSeed { team_id: Some(team_id), ..Default::default() });
}

/// #EXP-2171: New chat in this repository: Home's composer in the
/// repository's team with it picked.
pub(crate) fn open_home_with_repository(window: &mut Window, cx: &mut App, team_id: String, repository_id: String) {
    crate::composer_dialog::open_new(window, cx, ChatSeed { team_id: Some(team_id), repository_id: Some(repository_id), ..Default::default() });
}

pub(crate) fn navigate_to_chat(window: &mut Window, cx: &mut App, seed: ChatSeed) {
    navigate_to_chat_inner(window, cx, seed);
}

fn navigate_to_chat_inner(window: &mut Window, cx: &mut App, seed: ChatSeed) {
    // EXP-1037: a seed with a SUBJECT opens the composer prefilled in its own
    // dialog window instead of navigating — the ONE branch for all ten play
    // buttons ([`ChatSeed::has_subject`]). A dialog can open over any window,
    // undocked screens included, so this runs before the shell forwarding
    // below; the dialog's own navigations then hand back to whatever window
    // opened it (`owner_window_for`).
    if seed.has_subject() {
        crate::composer_dialog::open(window, cx, seed);
        return;
    }
    if crate::screens::screens_for_window(window, cx).is_none() {
        let window_id = window.window_handle().window_id();
        if let Some(owner) = crate::undock::owner_shell_for_window(window_id, cx) {
            // Deferred: a cross-window `update` from inside this window's
            // update silently no-ops.
            cx.defer(move |cx| {
                let _ = owner.update(cx, |_, window, cx| {
                    navigate_to_chat_inner(window, cx, seed.clone());
                    window.activate_window();
                });
            });
            return;
        }
    }
    // EXP-1212: held BEFORE the seed lands, so a cancelled leave leaves no
    // stale seed for the next Home.
    if let Some(hold) = leave_hold(window, cx, Some(&Screen::Home)) {
        hold(
            window,
            cx,
            Box::new(move |window, cx| navigate_to_chat_inner(window, cx, seed)),
        );
        return;
    }
    // EXP-851: NO list forcing. Home is a full-width screen and
    // carries no list (EXP-1192), nor does the session the composer starts.
    if let Some(nav) = nav_for_window_readonly(window, cx) {
        nav.update(cx, |nav, cx| {
            nav.pending_chat_seed = Some(seed);
            cx.notify();
        });
    }
    navigate_inner(window, cx, Screen::Home, PendingOrigin::Derive);
}

/// EXP-825: consume the composer seed (`None` = nothing pending). The chat
/// screen calls this at the top of every render, so a seed set while the
/// page is already up (Run clicked twice, a second issue's Start coding) is
/// applied on the notify it triggers.
/// #EDE-237: the composer seed a window's next Home takes (a Home opened
/// in a window of its own takes the seed of the window it came from).
pub(crate) fn set_pending_chat_seed(window: &Window, cx: &mut App, seed: ChatSeed) {
    set_window_chat_seed(window.window_handle().window_id(), seed, cx);
}

/// #EDE-237: [`set_pending_chat_seed`] by window id.
pub(crate) fn set_window_chat_seed(window_id: WindowId, seed: ChatSeed, cx: &mut App) {
    if let Some(nav) = nav_for_window_id(window_id, cx) {
        nav.update(cx, |nav, cx| {
            nav.pending_chat_seed = Some(seed);
            cx.notify();
        });
    }
}

/// #EDE-237: the window's pending composer seed, taken.
pub(crate) fn take_window_chat_seed(window_id: WindowId, cx: &mut App) -> Option<ChatSeed> {
    let nav = nav_for_window_id(window_id, cx)?;
    take_pending_chat_seed(&nav, cx)
}

pub(crate) fn take_pending_chat_seed(nav: &Entity<Navigation>, cx: &mut App) -> Option<ChatSeed> {
    if nav.read(cx).pending_chat_seed.is_none() {
        return None;
    }
    nav.update(cx, |nav, _| nav.pending_chat_seed.take())
}

/// Consume the pending tab-origin marker (EXP-288). `None` = the screen
/// change wasn't a real navigation (tab click / close-reactivation /
/// go-back) — the tab keeps whatever origin it has.
pub(crate) fn take_pending_origin(
    nav: &Entity<Navigation>,
    cx: &mut App,
) -> Option<PendingOrigin> {
    nav.update(cx, |nav, _| nav.pending_origin.take())
}

/// #EXP-2124: consume the screen the last [`navigate_replace`] replaced
/// (`None` = the screen change was no replace).
pub(crate) fn take_replaced_screen(nav: &Entity<Navigation>, cx: &mut App) -> Option<Screen> {
    nav.update(cx, |nav, _| nav.replaced.take())
}

/// #EXP-2124: the screen on show is `from`, which names its page loosely
/// (an empty device id = this device, an empty board id = the active
/// board): name it outright as `to`, in place (no history entry, no origin
/// change), so the page's tab and the screen are one key.
pub(crate) fn retarget_current_screen(nav: &Entity<Navigation>, cx: &mut App, from: &Screen, to: Screen) {
    nav.update(cx, |nav, cx| {
        if nav.screen.as_ref() == Some(from) {
            nav.screen = Some(to);
            cx.notify();
        }
    });
}

/// Set the active tab DIRECTLY — no back-stack push. Tab clicks and
/// tab-close reactivation use this (only real navigations stack); `None`
/// clears the center (last tab closed).
pub fn set_screen(window: &Window, cx: &mut App, screen: Option<Screen>) {
    if screen.as_ref().is_some_and(|screen| settings_dialog_entry(window, cx, screen)) {
        return;
    }
    // EXP-1212: a tab click from the New issue page leaves it (the page owns
    // no tab of its own), so it is held like any navigation.
    if let Some(hold) = leave_hold(window, cx, screen.as_ref()) {
        hold(window, cx, Box::new(move |window, cx| set_screen(window, cx, screen)));
        return;
    }
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    nav.update(cx, |nav, cx| {
        if nav.screen != screen {
            nav.screen = screen;
            nav.pending_origin = None;
            nav.pending_chat_seed = None;
            nav.replaced = None;
            cx.notify();
        }
    });
}

/// Select the window's active board (the top-bar picker) — re-scopes the
/// board-scoped surfaces (never the trunk: EXP-1133). Persisted alongside the
/// team so the next launch reopens on the same board (EXP-116).
pub fn set_active_board(window: &Window, cx: &mut App, board_id: String) {
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    let changed = nav.update(cx, |nav, cx| {
        if nav.last_board_id.as_deref() == Some(board_id.as_str()) {
            return false;
        }
        nav.last_board_id = Some(board_id.clone());
        cx.notify();
        true
    });
    if changed {
        persist_nav_state(cx, Some(board_id));
    }
}

/// EXP-1133: pick the repository the window's IDE surfaces show for the
/// ACTIVE team (the shared repo picker atop Files / Source Control) —
/// re-scopes the file tree, history, trunk sync and `+` shell at once.
/// Persisted per team so the next launch reopens on the same repo.
pub fn set_active_repo(window: &Window, cx: &mut App, repository_id: String) {
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    let Some(team_id) = screen_team_id(&nav, cx) else {
        return;
    };
    let changed = nav.update(cx, |nav, cx| {
        if nav.picked_repo(&team_id) == Some(repository_id.as_str()) {
            return false;
        }
        nav.repo_picks.insert(team_id.clone(), repository_id.clone());
        cx.notify();
        true
    });
    if changed {
        persist_repo_pick(cx, team_id, repository_id);
    }
}

/// Drop every history entry matching `pred` from BOTH the back and the
/// forward stack (EXP-525: a dismissed stale PR diff must not be
/// resurrectable via go-back; EXP-818: nor via go-forward, which is the
/// same history read the other way).
pub(crate) fn purge_from_history(
    window: &Window,
    cx: &mut App,
    pred: impl Fn(&Screen) -> bool,
) {
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    nav.update(cx, |nav, cx| {
        if nav.purge_history(pred) {
            cx.notify();
        }
    });
}

/// Pop the back stack (issue detail → board, …). EXP-818: the screen left
/// goes onto the forward stack, and the screen re-entered gets its list
/// column back (`screens::restore_origin_for_screen`) — the rail follows the
/// breadcrumb, not the other way round.
pub fn go_back(window: &Window, cx: &mut App) {
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    if nav.read(cx).can_go_back() {
        if let Some(hold) = leave_hold(window, cx, None) {
            hold(window, cx, Box::new(|window, cx| go_back(window, cx)));
            return;
        }
    }
    let landed = nav.update(cx, |nav, cx| {
        let previous = nav.step_back()?;
        cx.notify();
        Some(previous)
    });
    if let Some(screen) = landed {
        crate::screens::restore_origin_for_screen(window, cx, &screen);
    }
}

/// EXP-818: re-enter what [`go_back`] left (`cmd-]`, the mouse
/// forward button). No-op with nothing forward.
pub fn go_forward(window: &Window, cx: &mut App) {
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    if nav.read(cx).can_go_forward() {
        if let Some(hold) = leave_hold(window, cx, None) {
            hold(window, cx, Box::new(|window, cx| go_forward(window, cx)));
            return;
        }
    }
    let landed = nav.update(cx, |nav, cx| {
        let next = nav.step_forward()?;
        cx.notify();
        Some(next)
    });
    if let Some(screen) = landed {
        crate::screens::restore_origin_for_screen(window, cx, &screen);
    }
}

/// #EXP-2027: there is no team to switch to any more: a team the member
/// just created, joined or was pointed at shows OPEN in the sidebar (its
/// screens' team is derived from what they show).
pub fn reveal_team(_window: &Window, cx: &mut App, team_id: String) {
    remember_team(cx, team_id);
}

/// [`reveal_team`] without a window (a deep link before one opens).
pub(crate) fn remember_team(_cx: &mut App, team_id: String) {
    crate::ui_prefs::set_sidebar_folder_open(&domain::sidebar_tree::sidebar_team_open_key(&team_id), true);
}

// -----------------------------------------------------------------------
// Last-board persistence (`settings.json`, merge-preserving
// like the `deviceId` key — other subsystems' keys survive)
// -----------------------------------------------------------------------

const LAST_BOARD_KEY: &str = "lastBoardId";
/// EXP-1133: `{ teamId: repositoryId }` — the per-team repo picks.
const LAST_REPO_BY_TEAM_KEY: &str = "lastRepoByTeam";
/// ONE lock for every `settings.json` read-modify-write in this module.
static SETTINGS_WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn settings_json_path(cx: &App) -> Option<std::path::PathBuf> {
    cx.try_global::<crate::session::AuthContext>()
        .map(|auth| auth.data_dir.join("settings.json"))
}

/// A persisted non-empty string value (a fresh window's starting point).
fn load_settings_string(cx: &App, key: &str) -> Option<String> {
    let raw = std::fs::read_to_string(settings_json_path(cx)?).ok()?;
    serde_json::from_str::<serde_json::Value>(&raw)
        .ok()?
        .get(key)?
        .as_str()
        .filter(|id| !id.trim().is_empty())
        .map(str::to_string)
}

/// #EXP-2249: a persisted top-level value of `settings.json`.
pub(crate) fn load_setting(cx: &App, key: &str) -> Option<serde_json::Value> {
    let raw = std::fs::read_to_string(settings_json_path(cx)?).ok()?;
    serde_json::from_str::<serde_json::Value>(&raw).ok()?.get(key).cloned()
}

/// #EXP-2249: the last board this install showed (the issue recents' seed).
pub(crate) fn last_board_setting(cx: &App) -> Option<String> {
    load_settings_string(cx, LAST_BOARD_KEY)
}

/// #EXP-2249: write [`load_setting`]'s value (best-effort, off-thread).
pub(crate) fn persist_setting(cx: &mut App, key: String, value: serde_json::Value) {
    let Some(path) = settings_json_path(cx) else {
        return;
    };
    cx.background_executor()
        .spawn(async move {
            let _guard = SETTINGS_WRITE_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
            update_settings_json(&path, |object| {
                object.insert(key, value);
            });
        })
        .detach();
}

/// #EXP-1876: a persisted per-member value under `key` (`{ key: { member:
/// value } }` in `settings.json`): what this device remembers for the
/// signed-in member (the Assistant FAB's entrance, welcome, bubbled cards).
pub(crate) fn load_member_setting(cx: &App, key: &str, member: &str) -> Option<serde_json::Value> {
    let raw = std::fs::read_to_string(settings_json_path(cx)?).ok()?;
    serde_json::from_str::<serde_json::Value>(&raw).ok()?.get(key)?.get(member).cloned()
}

/// #EXP-1876: write [`load_member_setting`]'s value (best-effort,
/// off-thread, merged: every other member's entry stays).
pub(crate) fn persist_member_setting(cx: &mut App, key: &'static str, member: String, value: serde_json::Value) {
    let Some(path) = settings_json_path(cx) else {
        return;
    };
    cx.background_executor()
        .spawn(async move {
            let _guard = SETTINGS_WRITE_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
            update_settings_json(&path, |object| {
                let entry = object.entry(key.to_string()).or_insert_with(|| serde_json::Value::Object(Default::default()));
                if !entry.is_object() {
                    *entry = serde_json::Value::Object(Default::default());
                }
                if let Some(members) = entry.as_object_mut() {
                    members.insert(member, value);
                }
            });
        })
        .detach();
}

/// Remember the window's board for the next launch (best-effort,
/// off-thread); the sequence stamp (checked under the write lock) lets a
/// superseded snapshot skip instead of clobbering the newest.
/// `board_id: None` REMOVES the board key. #EXP-2027: no team is
/// remembered (there is no active team).
fn persist_nav_state(cx: &mut App, board_id: Option<String>) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);

    let Some(path) = settings_json_path(cx) else {
        return;
    };
    let seq = SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    cx.background_executor()
        .spawn(async move {
            let _guard = SETTINGS_WRITE_LOCK
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if SEQ.load(Ordering::SeqCst) != seq {
                return; // a newer snapshot is queued (or already written)
            }
            update_settings_json(&path, |object| {
                object.remove("lastTeamId");
                match board_id {
                    Some(board_id) => {
                        object.insert(
                            LAST_BOARD_KEY.to_string(),
                            serde_json::Value::String(board_id),
                        );
                    }
                    None => {
                        object.remove(LAST_BOARD_KEY);
                    }
                }
            });
        })
        .detach();
}

/// EXP-1133: the persisted per-team repo picks (empty when absent).
fn load_repo_picks(cx: &App) -> HashMap<String, String> {
    let Some(path) = settings_json_path(cx) else {
        return HashMap::new();
    };
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|root| root.get(LAST_REPO_BY_TEAM_KEY).cloned())
        .and_then(|picks| serde_json::from_value(picks).ok())
        .unwrap_or_default()
}

/// EXP-1133: remember ONE team's repo pick (best-effort, off-thread).
/// EXP-1142: merged into the persisted map, never the window's whole map
/// written over it — two windows picking repos for different teams used to
/// make the last writer win on disk (the in-memory picks were right).
fn persist_repo_pick(cx: &mut App, team_id: String, repository_id: String) {
    let Some(path) = settings_json_path(cx) else {
        return;
    };
    cx.background_executor()
        .spawn(async move {
            let _guard = SETTINGS_WRITE_LOCK
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            update_settings_json(&path, |object| {
                merge_repo_pick(object, &team_id, &repository_id);
            });
        })
        .detach();
}

/// Set `team_id`'s pick in the persisted `lastRepoByTeam` object, keeping
/// every other team's entry (a malformed value is replaced by a fresh map).
fn merge_repo_pick(
    object: &mut serde_json::Map<String, serde_json::Value>,
    team_id: &str,
    repository_id: &str,
) {
    let picks = object
        .entry(LAST_REPO_BY_TEAM_KEY.to_string())
        .or_insert_with(|| serde_json::Value::Object(Default::default()));
    if !picks.is_object() {
        *picks = serde_json::Value::Object(Default::default());
    }
    if let Some(picks) = picks.as_object_mut() {
        picks.insert(
            team_id.to_string(),
            serde_json::Value::String(repository_id.to_string()),
        );
    }
}

/// Read-modify-write `settings.json` under the cross-process settings lock
/// (the caller holds [`SETTINGS_WRITE_LOCK`]). BLOCKING; background only.
fn update_settings_json(
    path: &std::path::Path,
    mutate: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
) {
    let _settings = path.parent().map(api::settings_lock::locked);
    let mut root = std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::Value::Object(Default::default()));
    if let Some(object) = root.as_object_mut() {
        mutate(object);
    }
    let write = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut rendered =
            serde_json::to_string_pretty(&root).unwrap_or_else(|_| "{}".to_string());
        rendered.push('\n');
        // EXP-766: by rename, never a truncating write.
        api::atomic_file::write_atomic(path, &rendered)
    };
    if let Err(err) = write() {
        log::warn!("[ui] persisting nav state failed: {err}");
    }
}

/// Read-only registry lookup (used by mutators so a dispatch on a window
/// whose team never initialized nav — e.g. the login surface — is a
/// clean no-op instead of creating orphan state).
fn nav_for_window_readonly(window: &Window, cx: &App) -> Option<Entity<Navigation>> {
    let window_id = window.window_handle().window_id();
    cx.try_global::<NavRegistry>()
        .and_then(|registry| registry.by_window.get(&window_id).cloned())
}

/// Resolve the window a global action should target.
///
/// [`App::active_window`] is the right source. The fallback to the sole window
/// only matters on the Linux backend, where `active_window` is derived from the
/// compositor's `keyboard_focused_window` and can momentarily be `None` (e.g.
/// under focus-follows-mouse before the first keyboard enter); with a single
/// window there is no ambiguity. With several windows and no active one we
/// can't tell them apart, so we return `None` (unchanged prior behavior).
pub fn active_or_primary_window(cx: &App) -> Option<AnyWindowHandle> {
    // #EDE-237: eDE mode's page windows: the active one, else the newest.
    if crate::ede_component::is_component() {
        if let Some(window) = crate::ede_windows::any_page_window(cx) {
            return Some(window);
        }
    }
    if let Some(window) = cx.active_window() {
        return Some(window);
    }
    let windows = cx.windows();
    if windows.len() == 1 {
        windows.into_iter().next()
    } else {
        None
    }
}

/// Run `f` with the target window's `&mut Window`, **deferred**.
///
/// Every App-global `cx.on_action` handler runs INSIDE gpui's `window.update`:
/// [`gpui::Window::dispatch_action`] defers its work into
/// `window.update(|_, window, cx| dispatch_action_on_node(..))`, and the global
/// action listeners fire from there. `update_window_id` `.take()`s the window
/// out of its slot for the duration of an update, so calling `window.update`
/// *again* on that same window — synchronously, from the handler — finds `None`
/// and returns `Err("window not found")` WITHOUT ever running the closure (the
/// usual `let _ =` then swallows the error). That silent re-entrancy failure is
/// why every action-dispatched nav/dialog appeared completely dead.
///
/// Deferring lets the outer dispatch update unwind first (window back in its
/// slot), so the re-entrant `window.update` succeeds and `f` actually runs.
pub fn on_active_window(cx: &mut App, f: impl FnOnce(&mut Window, &mut App) + 'static) {
    let Some(window) = active_or_primary_window(cx) else {
        return;
    };
    cx.defer(move |cx| {
        let _ = window.update(cx, move |_, window, cx| f(window, cx));
    });
}

/// Register the App-global action handlers (call once from `ui::init`).
/// Actions navigate the **active** window — nav actions only ever originate
/// from user interaction (sidebar, menus, future keymap), which happens in
/// the active window.
pub fn init(cx: &mut App) {
    // EXP-851: My Issues / Inbox are the two tabs of the ONE Inbox SCREEN
    // (EXP-186's tabs, carried on the screen since the tool column went).
    cx.on_action(|_: &OpenMyIssues, cx| {
        on_active_window(cx, crate::sidebar::open_my_issues);
    });
    cx.on_action(|_: &OpenInbox, cx| {
        on_active_window(cx, crate::inbox_popover::open);
    });
    cx.on_action(|_: &OpenSettings, cx| on_active_window(cx, |window, cx| open_settings(window, cx, None)));
    // EXP-1170: "New issue" (the §3.6 unit action). #EXP-2696: THE New
    // composer, floating, on its Issue tab and the window's active board.
    cx.on_action(|_: &NewIssue, cx| {
        on_active_window(cx, |window, cx| {
            let nav = nav_for_window(window, cx);
            let board_id = new_issue_board(&nav, cx);
            crate::composer_dialog::open_new(window, cx, ChatSeed::new_issue(board_id));
        });
    });
    cx.on_action(|_: &OpenSourceControl, cx| navigate_active(cx, Screen::SourceControl));
    // Manual freshness sync (fetch + ff-only catch-up) on the trunk engine.
    cx.on_action(|_: &SyncNow, cx| {
        on_active_window(cx, |window, cx| {
            let shared = crate::sidebar::rail_shared_for_window(window, cx);
            let trunk_sync = shared.read(cx).trunk_sync().clone();
            trunk_sync.update(cx, |engine, cx| engine.refresh(window, cx));
        });
    });
    // The picker selects a board (scope) and opens its issue list — EXP-851
    // made that a SCREEN (`Screen::BoardIssues`), not a tool window.
    cx.on_action(|action: &OpenBoard, cx| {
        let board_id = action.board_id.clone();
        on_active_window(cx, move |window, cx| {
            // EXP-1212: the three steps are ONE held move on a New issue page.
            let target = Screen::BoardIssues {
                board_id: board_id.clone(),
            };
            leave_held(window, cx, Some(&target), move |window, cx| {
                // #EXP-2027: a board of any team opens as it is (its
                // screen's team is the board's; there is no switch).
                set_active_board(window, cx, board_id.clone());
                navigate(window, cx, Screen::BoardIssues { board_id });
            });
        });
    });
    cx.on_action(|action: &OpenIssue, cx| {
        let issue_id = action.issue_id.clone();
        navigate_active(cx, Screen::IssueDetail { issue_id });
    });
    // #EXP-2027: a team named from outside (a deep link, a fresh team)
    // shows open in the sidebar; nothing switches.
    cx.on_action(|action: &SwitchTeam, cx| {
        let team_id = action.team_id.clone();
        on_active_window(cx, move |window, cx| {
            reveal_team(window, cx, team_id);
            navigate(window, cx, Screen::Home);
        });
    });
    // EXP-723: the rail's account menu is What's new / About / Sign out. Both
    // of the first two are App-global actions so the keymap can bind them;
    // the rail's own affordances still call the openers directly (EXP-17).
    cx.on_action(|_: &OpenWhatsNew, cx| {
        on_active_window(cx, |window, cx| {
            crate::changelog::open_whats_new(window, cx);
        });
    });
    cx.on_action(|_: &OpenAbout, cx| {
        on_active_window(cx, |window, cx| {
            crate::sidebar::select_settings_section(
                window,
                cx,
                crate::settings::SettingsSection::About,
            );
            navigate(window, cx, Screen::Settings);
        });
    });
    cx.on_action(|_: &GoBack, cx| {
        on_active_window(cx, |window, cx| go_back(window, cx));
    });
    cx.on_action(|_: &GoForward, cx| {
        on_active_window(cx, |window, cx| go_forward(window, cx));
    });
    // App-global back/forward bindings (§8.11): `cmd-[` / `cmd-]` on macOS.
    // EXP-870: no Alt+arrow chords — the mouse's back/forward buttons
    // dispatch the same two actions from the shell root
    // (`shell::Shell::render`).
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-[", GoBack, None),
        gpui::KeyBinding::new("cmd-]", GoForward, None),
    ]);
}

/// DEV-ONLY `EXP_DEV_TOUR=<screen>@<seconds>,…` (#LOGS-3/4/5, same family as
/// `EXP_DEV_SCREEN`): for each step, wait its seconds, then navigate the
/// active window to its `EXP_DEV_SCREEN` value, so `EXP_FRAME_STATS=1` runs
/// replay the same opens with no synthetic input. Each step prints `[dev-tour] <screen>` to stderr. Unset in
/// normal runs; never document for users.
pub fn start_dev_tour(cx: &mut App) {
    let Ok(spec) = std::env::var("EXP_DEV_TOUR") else { return };
    let steps: Vec<(String, f32)> = spec
        .split(',')
        .filter_map(|step| {
            let (screen, secs) = step.trim().rsplit_once('@')?;
            Some((screen.to_string(), secs.parse().ok()?))
        })
        .collect();
    cx.spawn(async move |cx| {
        for (spec, secs) in steps {
            cx.background_executor().timer(std::time::Duration::from_secs_f32(secs)).await;
            // `issue:longest` = the synced issue with the longest description.
            let spec = if spec == "issue:longest" {
                let Some(id) = cx.update(|cx| {
                    let issues = Store::global(cx).collections().issues.read(cx);
                    eprintln!("[dev-tour] {} issues synced", issues.iter().count());
                    issues.iter().max_by_key(|issue| issue.description.as_deref().map_or(0, str::len)).map(|issue| issue.id.clone())
                }) else { continue };
                format!("issue:{id}")
            } else {
                spec
            };
            let Some(screen) = parse_dev_screen(&spec) else { continue };
            eprintln!("[dev-tour] {spec}");
            let _ = cx.update(|cx| {
                crate::tab_probe::begin(&spec, &screen);
                on_active_window(cx, move |window, cx| navigate_from_rail(window, cx, screen));
            });
            cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            let _ = cx.update(|cx| {
                on_active_window(cx, |window, cx| {
                    let nav = nav_for_window(window, cx);
                    eprintln!("[dev-tour] on {:?}", resolved_screen(&nav, cx));
                });
            });
        }
        eprintln!("[dev-tour] done");
    })
    .detach();
}

fn navigate_active(cx: &mut App, screen: Screen) {
    on_active_window(cx, move |window, cx| {
        navigate(window, cx, screen);
    });
}

// -----------------------------------------------------------------------
// Default-screen resolution (shared by screens panel + sidebar highlight)
// -----------------------------------------------------------------------

/// The window's active SCREEN. With no explicit navigation yet (a fresh
/// window, a team switch, the last tab closed) a team that HAS boards lands
/// on [`default_screen`]. `None` (the empty state) means there is genuinely
/// nothing to show: no team, or no board yet ("No boards yet").
pub fn resolved_screen(nav: &Entity<Navigation>, cx: &App) -> Option<Screen> {
    if let Some(screen) = nav.read(cx).screen.clone() {
        return Some(screen);
    }
    // `try_global`: the panel-rehydrate tests build windows without a store.
    let collections = Store::try_global(cx)?.collections();
    let team_id = fallback_team_id(cx)?;
    default_screen(!collections.boards_in_team(&team_id, cx).is_empty())
}

/// EXP-1192/EXP-1253: the landing screen — HOME, with or
/// without a board (a board-less team's home carries the Getting started
/// block, whose first card creates one). Pure for the test.
fn default_screen(_team_has_boards: bool) -> Option<Screen> {
    Some(Screen::Home)
}

/// Whether the teams + boards shapes have seen their first
/// `up-to-date` — the gate between "skeleton" and real empty states.
pub fn shapes_ready(cx: &App) -> bool {
    let collections = Store::global(cx).collections();
    collections.boards.read(cx).is_ready() && collections.teams.read(cx).is_ready()
}

/// The window's active BOARD — the scope every repo-backed surface (files
/// tree, git chrome, run configs, source control, `+` shell cwd, board
/// picker, All Issues list) resolves through. Resolution order: the
/// explicitly picked board (while it still exists in the active
/// team), then the active issue tab's board (its synced row), then
/// the team's first board.
pub fn active_board_id(nav: &Entity<Navigation>, cx: &App) -> Option<String> {
    let collections = Store::global(cx).collections();
    // #EXP-2027: the screen's own team (a board's, an issue's, a chat's).
    let team_id = screen_team_id(nav, cx)?;
    if let Some(picked) = nav.read(cx).last_board_id.clone() {
        let still_here = collections
            .boards
            .read(cx)
            .get(&picked)
            .is_some_and(|board| board.team_id == team_id);
        if still_here {
            return Some(picked);
        }
    }
    // EXP-851: the board LIST screen names its board outright.
    if let Some(Screen::BoardIssues { board_id }) = resolved_screen(nav, cx) {
        if !board_id.is_empty()
            && collections
                .boards
                .read(cx)
                .get(&board_id)
                .is_some_and(|board| board.team_id == team_id)
        {
            return Some(board_id);
        }
    }
    // EXP-1170: so does the New issue page (unless it is the sentinel).
    if let Some(Screen::IssueDraft { board_id, .. }) = resolved_screen(nav, cx) {
        if !board_id.is_empty()
            && collections
                .boards
                .read(cx)
                .get(&board_id)
                .is_some_and(|board| board.team_id == team_id)
        {
            return Some(board_id);
        }
    }
    if let Some(Screen::IssueDetail { issue_id }) = resolved_screen(nav, cx) {
        if let Some(board_id) = collections
            .issues
            .read(cx)
            .get(&issue_id)
            .map(|issue| issue.board_id.clone())
        {
            return Some(board_id);
        }
    }
    collections
        .boards_in_team(&team_id, cx)
        .first()
        .map(|board| board.id.clone())
}

/// #EXP-2249 (scope-picker.json `context`): the board "New issue" opens on
/// from the screen on show: the screen's board, else its team's (the last
/// used, else the first), else the empty sentinel (the page's own resolver
/// decides, never silently the first team). `None` = there is no board.
pub(crate) fn new_issue_board(nav: &Entity<Navigation>, cx: &mut App) -> Option<String> {
    let collections = Store::global(cx).collections().clone();
    collections.boards.read(cx).iter().next()?;
    let screen = resolved_screen(nav, cx);
    let board_id = match &screen {
        Some(Screen::BoardIssues { board_id }) if board_id.is_empty() => nav.read(cx).last_board_id.clone(),
        Some(Screen::BoardIssues { board_id } | Screen::IssueDraft { board_id, .. }) => Some(board_id.clone()),
        Some(Screen::IssueDetail { issue_id }) => collections.issues.read(cx).get(issue_id).map(|issue| issue.board_id.clone()),
        _ => None,
    };
    let team_id = screen.as_ref().and_then(|screen| team_of_screen(screen, nav, cx));
    let open = crate::scope_pill::Open {
        context: domain::scope_picker::ScopeContext { board_id, team_id, ..Default::default() },
        ..Default::default()
    };
    let resolved = crate::scope_pill::resolve(crate::scope_pill::Surface::Issue, &open, cx);
    Some(match resolved.reason {
        Some(domain::scope_picker::ScopeReason::Context) => resolved.board_id.unwrap_or_default(),
        _ => String::new(),
    })
}

/// #EXP-2027 (sidebar-tree.json): the team of the screen on show, DERIVED
/// from what it shows: a board's (its list, an issue, a New issue page), an
/// agent's, an app's, a chat's or session's, the team whose settings are
/// open, a creation page's. There is no active team: a screen that belongs
/// to none (Home, Chats, a device) reads [`fallback_team_id`], the first
/// of the member's teams, for what still needs one (a board scope, the
/// trunk's repository); lists that span teams read every team instead.
pub fn screen_team_id(nav: &Entity<Navigation>, cx: &App) -> Option<String> {
    let screen = nav.read(cx).screen.clone();
    screen
        .as_ref()
        .and_then(|screen| team_of_screen(screen, nav, cx))
        .filter(|team| Store::try_global(cx).is_some_and(|store| store.collections().teams.read(cx).get(team).is_some()))
        .or_else(|| fallback_team_id(cx))
}

/// The team of the screen on show, when it has one (no fallback).
pub(crate) fn shown_team_id(nav: &Entity<Navigation>, cx: &App) -> Option<String> {
    let screen = nav.read(cx).screen.clone()?;
    team_of_screen(&screen, nav, cx)
}

/// The team `screen` shows something of, when it shows one.
pub(crate) fn team_of_screen(screen: &Screen, nav: &Entity<Navigation>, cx: &App) -> Option<String> {
    let collections = Store::try_global(cx)?.collections();
    let board_team = |board_id: &str| {
        let board_id = if board_id.is_empty() { nav.read(cx).last_board_id.clone()? } else { board_id.to_string() };
        collections.boards.read(cx).get(&board_id).map(|board| board.team_id.clone())
    };
    match screen {
        Screen::BoardIssues { board_id } | Screen::IssueDraft { board_id, .. } => board_team(board_id),
        Screen::IssueDetail { issue_id } => {
            let board = collections.issues.read(cx).get(issue_id).map(|issue| issue.board_id.clone())?;
            board_team(&board)
        }
        Screen::Agent { agent_id } => {
            let id = crate::agent_screen::resolve_agent_id(agent_id, cx);
            collections.agents.read(cx).get(&id).and_then(|agent| agent.team_id.clone())
        }
        Screen::App { app } | Screen::AppRun { app } => collections
            .apps
            .read(cx)
            .iter()
            .find(|row| row.id == *app || row.slug == *app)
            .and_then(|row| row.team_id.clone()),
        Screen::Chat { session_id } | Screen::Session { session_id } => crate::session_data::session(session_id, cx).and_then(|session| session.team_id),
        Screen::Settings => nav.read(cx).settings_team.clone(),
        Screen::NewItem { team_id, .. } => Some(team_id.clone()),
        Screen::DesignSystems { team_id } => Some(team_id.clone()).filter(|id| !id.is_empty()),
        Screen::DesignSystem { id } | Screen::DesignSystemEditor { id } => collections.design_systems.read(cx).get(id).and_then(|row| row.team_id.clone()),
        Screen::Repository { repository_id } => collections.repository(repository_id, cx).map(|repo| repo.team_id),
        _ => None,
    }
}

/// #EXP-2027: the team a screen with none of its own falls back to (the
/// dev captures' `EXP_DEV_TEAM`, else the member's first team by name with a
/// board).
pub fn fallback_team_id(cx: &App) -> Option<String> {
    let collections = Store::try_global(cx)?.collections();
    if let Some(dev) = dev_team().filter(|id| collections.teams.read(cx).get(id).is_some()) {
        return Some(dev);
    }
    let teams = collections.teams_sorted(cx);
    teams
        .iter()
        .find(|team| !collections.boards_in_team(&team.id, cx).is_empty())
        .or_else(|| teams.first())
        .map(|team| team.id.clone())
}

/// DEV-ONLY: `EXP_DEV_TEAM` (the captures' team).
pub(crate) fn dev_team() -> Option<String> {
    std::env::var("EXP_DEV_TEAM").ok().map(|id| id.trim().to_string()).filter(|id| !id.is_empty())
}

/// #EXP-2549 (settings-nav.json `dialog` OPENING): open the Settings
/// dialog. `team` Some = a team's menu › Settings: that team in the
/// switcher, on its first visible team page; `None` = the gear: the page
/// last open in this app run, else Account (the dialog's team stays, else
/// the shown screen's, else the first team).
pub fn open_settings(window: &mut Window, cx: &mut App, team: Option<String>) {
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    let visited = nav.read(cx).settings_visited;
    let section = match &team {
        Some(team_id) => Some(crate::settings::dialog::first_team_section(crate::settings::is_owner(cx, team_id))),
        None if visited => None,
        None => Some(crate::settings::SettingsSection::Account),
    };
    if let Some(team) = team {
        nav.update(cx, |nav, cx| {
            if nav.settings_team.as_deref() != Some(team.as_str()) {
                nav.settings_team = Some(team);
                cx.notify();
            }
        });
    }
    if let Some(section) = section {
        crate::sidebar::select_settings_section(window, cx, section);
    }
    open_settings_dialog(window, cx);
}

/// #EXP-2549: raise the Settings dialog on the page selected now (the
/// dialog's team: the one set, else the shown screen's, else the first).
pub(crate) fn open_settings_dialog(window: &Window, cx: &mut App) {
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    let team = nav.read(cx).settings_team.clone().filter(|team| Store::try_global(cx).is_some_and(|store| store.collections().teams.read(cx).get(team).is_some()));
    let team = team.or_else(|| shown_team_id(&nav, cx)).or_else(|| fallback_team_id(cx));
    nav.update(cx, |nav, cx| {
        nav.settings_team = team;
        nav.settings_open = true;
        nav.settings_visited = true;
        cx.notify();
    });
}

/// #EXP-2549: close the Settings dialog (×, Escape, the scrim).
pub(crate) fn close_settings_dialog(window: &Window, cx: &mut App) {
    let Some(nav) = nav_for_window_readonly(window, cx) else {
        return;
    };
    nav.update(cx, |nav, cx| {
        if nav.settings_open {
            nav.settings_open = false;
            cx.notify();
        }
    });
}

/// #EXP-2549: whether the window's Settings dialog is up.
pub(crate) fn settings_dialog_open(window: &Window, cx: &App) -> bool {
    nav_for_window_readonly(window, cx).is_some_and(|nav| nav.read(cx).settings_open)
}

/// #EXP-2549: a navigation to Settings (or a device's settings page) is
/// the dialog: raised on its page, the screen untouched. `true` = handled.
fn settings_dialog_entry(window: &Window, cx: &mut App, screen: &Screen) -> bool {
    match screen {
        Screen::Settings => {
            open_settings_dialog(window, cx);
            true
        }
        Screen::DeviceSettings { device_id } => {
            let section = crate::settings::dialog::device_section(device_id, cx);
            let handle = window.window_handle();
            open_settings_dialog(window, cx);
            // The selection lives on the rail state, which needs the window
            // mutably: the next turn.
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| crate::sidebar::select_settings_section(window, cx, section));
            });
            true
        }
        _ => false,
    }
}

/// #EXP-2549: the team the Settings dialog's team pages show: the
/// switcher's while the dialog is up (else the fallback team), the shown
/// screen's otherwise (a settings pane on a page of its own, the repo page).
pub fn settings_team_id(nav: &Entity<Navigation>, cx: &App) -> Option<String> {
    if !nav.read(cx).settings_open {
        return screen_team_id(nav, cx);
    }
    nav.read(cx)
        .settings_team
        .clone()
        .filter(|team| Store::try_global(cx).is_some_and(|store| store.collections().teams.read(cx).get(team).is_some()))
        .or_else(|| fallback_team_id(cx))
}

/// #EXP-2027: the window's strip is ONE for every team (there is no team to
/// park tabs under).
pub(crate) fn tabs_team_id(_nav: &Entity<Navigation>, _cx: &App) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EXP-1037: the ONE routing rule — a seed with a subject (issues or an
    /// action) opens the composer DIALOG, a subject-less one still navigates
    /// to Home. Every play button funnels through it.
    #[test]
    fn only_a_seed_with_a_subject_opens_the_dialog() {
        assert!(!ChatSeed::default().has_subject());
        // A plain seed may still carry text and a device.
        let chat = ChatSeed {
            text: Some("hi".into()),
            device_id: Some("dev-1".into()),
            ..Default::default()
        };
        assert!(!chat.has_subject());
        assert!(ChatSeed::issues(vec!["issue-1".into()]).has_subject());
        assert!(ChatSeed::issues(vec!["issue-1".into(), "issue-2".into()]).has_subject());
        // An EMPTY issue list is no subject at all.
        assert!(!ChatSeed::issues(Vec::new()).has_subject());
    }

    /// EXP-686: the three full-page rail screens each have their own
    /// `EXP_DEV_SCREEN` value — a capture run reaches Devices and an action's
    /// page without synthetic input, and the pre-split `actions` value keeps
    /// meaning the Actions list.
    #[test]
    fn dev_screen_values_cover_the_full_page_screens() {
        assert_eq!(parse_dev_screen("devices"), Some(Screen::Device { device_id: String::new() }));
        // VAPP-90: the Exponential UI kitchen sink (the view-catalog's
        // desktop drive for `exponential-ui-kitchen-sink`).
        assert_eq!(
            parse_dev_screen("exponential-ui-kitchen-sink"),
            Some(Screen::ExponentialUiKitchenSink)
        );
        // VAPP-110: one app's editor (by slug or id).
        assert_eq!(
            parse_dev_screen("app:team-dashboard"),
            Some(Screen::App { app: "team-dashboard".into() })
        );
        // VAPP-177: `app:<slug>:<tab>` = that app's editor (the tab is the
        // editor's to read).
        assert_eq!(
            parse_dev_screen("app:working-hours:versions"),
            Some(Screen::App { app: "working-hours".into() })
        );
        assert!(!Screen::App { app: "a".into() }.is_detail());
        // VAPP-242: one app's run view (by slug or id).
        assert_eq!(parse_dev_screen("run:working-hours"), Some(Screen::AppRun { app: "working-hours".into() }));
        assert_eq!(parse_dev_screen("run:crm/contacts"), Some(Screen::AppRun { app: "crm".into() }));
        assert!(!Screen::AppRun { app: "a".into() }.is_detail());
        // #EXP-3001: the design systems' pages.
        assert_eq!(parse_dev_screen("design-systems"), Some(Screen::DesignSystems { team_id: String::new() }));
        assert_eq!(parse_dev_screen("design-system"), Some(Screen::DesignSystem { id: String::new() }));
        assert_eq!(parse_dev_screen("design-system:d1"), Some(Screen::DesignSystem { id: "d1".into() }));
        assert_eq!(parse_dev_screen("design-system-editor:d1"), Some(Screen::DesignSystemEditor { id: "d1".into() }));
        // VAPP-93: every specimen id of the site (view `exponential-ui-<x>`).
        assert_eq!(
            parse_dev_screen("exponential-ui-button"),
            Some(Screen::ExponentialUiSpecimen { id: "exponential-ui-button".into() })
        );
        assert_eq!(
            parse_dev_screen("exponential-ui-demo"),
            Some(Screen::ExponentialUiSpecimen { id: "exponential-ui-demo".into() })
        );
        assert_eq!(parse_dev_screen("exponential-ui-nope"), None);
        // EXP-1259: one dev-only specimen (view `feedback-states`).
        assert_eq!(
            parse_dev_screen("specimen:feedback-states"),
            Some(Screen::Specimen { id: "feedback-states".into() })
        );
        assert_eq!(parse_dev_screen("specimen:nope"), None);
        // #EXP-1779: the old prefix is gone.
        assert_eq!(parse_dev_screen("styleguide:feedback-states"), None);
        // EXP-878: a capture run reaches the Drafts page.
        assert_eq!(parse_dev_screen("drafts"), Some(Screen::Drafts));
        // EXP-1170: a fresh New issue page — a minted id, the active board.
        match parse_dev_screen("draft") {
            Some(Screen::IssueDraft {
                draft_id,
                board_id,
                status_id,
            }) => {
                assert!(!draft_id.is_empty());
                assert!(board_id.is_empty(), "the active-board sentinel");
                assert_eq!(status_id, None);
            }
            other => panic!("draft parsed to {other:?}"),
        }
        // NEW-6: the Actions page and an action's page are gone (prompts
        // live in the composer's `/` menu and Settings → Prompts).
        assert_eq!(parse_dev_screen("actions"), None);
        assert_eq!(parse_dev_screen("automations"), None);
        assert_eq!(parse_dev_screen("action:act-1"), None);
        // EXP-1294: Home and the Chats page; Reviews and the old `chat`
        // spellings are gone with their screens.
        assert_eq!(parse_dev_screen("home"), Some(Screen::Home));
        assert_eq!(parse_dev_screen("chats"), Some(Screen::Chats));
        // VAPP-242: the Apps page is gone.
        assert_eq!(parse_dev_screen("apps"), None);
        assert_eq!(parse_dev_screen("reviews"), None);
        assert_eq!(parse_dev_screen("chat"), None);
        assert_eq!(parse_dev_screen("chat?issues=a"), None);
        // EXP-818: Usage folded into the Devices page.
        assert_eq!(parse_dev_screen("usage"), Some(Screen::Device { device_id: String::new() }));
        assert_eq!(parse_dev_screen("settings"), Some(Screen::Settings));
        // EXP-238: the legacy Account value still lands on Settings.
        assert_eq!(parse_dev_screen("account"), Some(Screen::Settings));
        assert_eq!(
            parse_dev_screen("issue:abc"),
            Some(Screen::IssueDetail { issue_id: "abc".into() })
        );
        assert_eq!(parse_dev_screen("nonsense"), None);
        // The old EXP-530 tab values were never screens.
        assert_eq!(parse_dev_screen("suggestions"), None);
    }

    /// EXP-851: the rail's tool windows are SCREENS — both spellings of every
    /// capture drive (`EXP_DEV_SCREEN` and the legacy `EXP_DEV_TOOL`) land on
    /// the same screen, so the committed view catalog keeps resolving.
    #[test]
    fn the_list_screens_have_dev_values_under_both_spellings() {
        let board = Screen::BoardIssues {
            board_id: String::new(),
        };
        for spec in ["board-issues", "board", "issues"] {
            assert_eq!(parse_dev_screen(spec), Some(board.clone()), "{spec}");
            assert_eq!(dev_tool_screen(spec), Some(board.clone()), "{spec}");
        }
        // #FEED-191: the Inbox = a popover over Home, My issues = a pill.
        assert_eq!(parse_dev_screen("inbox"), Some(Screen::Home));
        assert_eq!(dev_tool_screen("inbox"), Some(Screen::Home));
        assert_eq!(parse_dev_screen("inbox-my-issues"), Some(board.clone()));
        assert_eq!(dev_tool_screen("my-issues"), Some(board.clone()));
        // SLOP-4: the Support screens are gone with the helpdesk.
        assert_eq!(parse_dev_screen("support"), None);
        assert_eq!(parse_dev_screen("support:t1"), None);
        assert_eq!(dev_tool_screen("support"), None);
        assert_eq!(parse_dev_screen("files"), Some(Screen::Files));
        assert_eq!(dev_tool_screen("files"), Some(Screen::Files));
        assert_eq!(parse_dev_screen("source-control"), Some(Screen::SourceControl));
        assert_eq!(dev_tool_screen("source-control"), Some(Screen::SourceControl));
        // EXP-818 spellings the catalog still carries land on Home; the
        // Recent-runs and Reviews ones went with their surfaces (EXP-1294).
        assert_eq!(dev_tool_screen("agent"), Some(Screen::Home));
        assert_eq!(dev_tool_screen("sessions"), Some(Screen::Home));
        assert_eq!(dev_tool_screen("history"), None);
        assert_eq!(dev_tool_screen("reviews"), None);
        assert_eq!(dev_tool_screen("nonsense"), None);
    }

    /// EXP-1294: the Chats page is a full page that lends NO list — the
    /// chat it opens shows full width, Back returns through history.
    /// Neither a tab nor undockable (an ISSUE is both).
    #[test]
    fn chats_lends_no_list() {
        assert!(!Screen::Chats.is_detail());
        assert!(!Screen::Chats.undockable());
        // VAPP-242: so is an app's run view.
        let run = Screen::AppRun { app: "a".into() };
        assert!(!run.is_detail());
        assert!(!run.undockable());
        assert!(!Screen::Home.is_detail());
        assert!(Screen::IssueDetail {
            issue_id: "i1".into()
        }
        .undockable());
    }

    /// #EXP-1849: a root with both `app_id` and `agent_id` is an APP: its
    /// chat, session or agent route (and its agent's) opens the app editor.
    #[test]
    fn an_app_root_opens_the_app_exp_1849() {
        let row = |id: &str, parent: Option<&str>, agent: Option<&str>, app: Option<&str>| domain::rows::SessionRow {
            id: id.to_string(),
            parent_id: parent.map(str::to_string),
            agent_id: agent.map(str::to_string),
            app_id: app.map(str::to_string),
            ..Default::default()
        };
        let rows = [
            row("s-app", None, Some("ag-ops"), Some("app-ops")),
            row("s-app-child", Some("s-app"), None, None),
            row("s-agent", None, Some("ag-scout"), None),
        ];
        let open = |screen: Screen| {
            app_screen_of(
                screen,
                |id| rows.iter().find(|row| row.id == id).cloned(),
                |agent| (agent == "ag-ops").then(|| "app-ops".to_string()),
            )
        };
        let app = Screen::App { app: "app-ops".into() };
        assert_eq!(open(Screen::Chat { session_id: "s-app".into() }), app);
        assert_eq!(open(Screen::Session { session_id: "s-app".into() }), app);
        assert_eq!(open(Screen::Agent { agent_id: "ag-ops".into() }), app);
        assert_eq!(open(Screen::Agent { agent_id: "s-app".into() }), app);
        let child = Screen::Session { session_id: "s-app-child".into() };
        assert_eq!(open(child.clone()), child);
        let agent = Screen::Agent { agent_id: "ag-scout".into() };
        assert_eq!(open(agent.clone()), agent);
    }

    /// #EXP-1456 (inbox-route.json `sessionCases`): the viewer's own agent
    /// conversation opens the agent's page, a teammate's and a child under
    /// it their session, a chat root the chat, a chat child (and an
    /// unsynced row) the session view.
    #[test]
    fn session_screen_follows_the_inbox_route_rule() {
        let row = |id: &str, root: &str, agent: Option<&str>, user: &str| domain::rows::SessionRow {
            id: id.to_string(),
            root_id: Some(root.to_string()),
            agent_id: agent.map(str::to_string),
            user_id: Some(user.to_string()),
            ..Default::default()
        };
        let rows = [
            row("s-assistant", "s-assistant", Some("a-assistant"), "u-me"),
            row("s-agent-child", "s-assistant", None, "u-me"),
            row("s-theirs", "s-theirs", Some("a-scout"), "u-jonas"),
            row("s-chat", "s-chat", None, "u-jonas"),
            row("s-child", "s-chat", None, "u-me"),
            // #EXP-1990: a team agent's group chat, started by its owner.
            row("s-group", "s-group", Some("a-release"), "u-jonas"),
            row("s-group-child", "s-group", None, "u-jonas"),
        ];
        let open = |id: &str| {
            session_screen_with(
                id,
                |id| rows.iter().find(|row| row.id == id).cloned(),
                Some("u-me"),
                |root| root.id == "s-group",
            )
        };
        let session = |id: &str| Screen::Session { session_id: id.to_string() };
        assert_eq!(open("s-assistant"), Screen::Agent { agent_id: "a-assistant".to_string() });
        assert_eq!(open("s-agent-child"), session("s-agent-child"));
        assert_eq!(open("s-theirs"), session("s-theirs"));
        assert_eq!(open("s-chat"), Screen::Chat { session_id: "s-chat".to_string() });
        assert_eq!(open("s-child"), session("s-child"));
        assert_eq!(open("s-missing"), session("s-missing"));
        // #EXP-1990: a group chat opens the agent's page for every member.
        assert_eq!(open("s-group"), Screen::Agent { agent_id: "a-release".to_string() });
        assert_eq!(open("s-group-child"), session("s-group-child"));
    }

    /// #FEED-191 (chats.json THE WAY BACK): a link's screen wears the Back while
    /// the screen it left is the history's previous one, through a pop and a
    /// forward too; the same screens reached another way wear none.
    #[test]
    fn a_session_link_gives_its_screen_the_back() {
        let agent = Screen::Agent { agent_id: "a1".into() };
        let chat = Screen::Chat { session_id: "t1".into() };
        let other = Screen::Chat { session_id: "t2".into() };
        let mut nav = Navigation::new();
        nav.screen = Some(agent.clone());
        assert_eq!(nav.session_back(), None);
        // The rail: history, but no Back.
        nav.advance(other.clone(), PendingOrigin::Rail, None);
        assert_eq!(nav.session_back(), None);
        nav.step_back();
        // The card's open.
        nav.note_session_link(agent.clone(), chat.clone());
        nav.advance(chat.clone(), PendingOrigin::Derive, None);
        assert_eq!(nav.session_back(), Some(&agent));
        // Popped: the agent has none; forward again: back on.
        nav.step_back();
        assert_eq!(nav.session_back(), None);
        nav.step_forward();
        assert_eq!(nav.session_back(), Some(&agent));
        // A chain pops link by link.
        nav.note_session_link(chat.clone(), other.clone());
        nav.advance(other.clone(), PendingOrigin::Derive, None);
        assert_eq!(nav.session_back(), Some(&chat));
        nav.step_back();
        assert_eq!(nav.session_back(), Some(&agent));
        // The cap keeps the newest; a repeat refreshes, never doubles.
        for ix in 0..SESSION_LINKS_CAP * 2 {
            nav.note_session_link(agent.clone(), Screen::Chat { session_id: format!("x{ix}") });
        }
        nav.note_session_link(agent.clone(), Screen::Chat { session_id: format!("x{}", SESSION_LINKS_CAP * 2 - 1) });
        assert_eq!(nav.session_links.len(), SESSION_LINKS_CAP);
    }

    /// EXP-746: a capture run (and a debug session) reaches ONE coding
    /// session's screen by its row id, the same shape as `issue:`.
    #[test]
    fn dev_screen_parses_a_session_id() {
        assert_eq!(
            parse_dev_screen("session:5f2a"),
            Some(Screen::Session {
                session_id: "5f2a".into()
            })
        );
        // The prefix is the whole grammar: a bare word is not a session.
        assert_eq!(parse_dev_screen("session"), None);
        // An empty id parses (it simply matches no row) — the screen degrades
        // to its generic title rather than the app pre-routing nowhere.
        assert_eq!(
            parse_dev_screen("session:"),
            Some(Screen::Session {
                session_id: String::new()
            })
        );
    }

    /// EXP-1294: the capture lane's `chat:<uuid>` and `agent:<uuid>`
    /// drives open that root's tab; neither a chat nor an agent's channel
    /// carries a list (full width, whatever opened them).
    #[test]
    fn dev_screen_parses_a_chat_and_an_agent_id() {
        let chat = Screen::Chat {
            session_id: "5d7a".into(),
        };
        assert_eq!(parse_dev_screen("chat:5d7a"), Some(chat.clone()));
        assert_eq!(parse_dev_screen("chat"), None);
        assert!(chat.is_detail());
        assert!(!chat.undockable());
        let agent = Screen::Agent {
            agent_id: "a1".into(),
        };
        assert_eq!(parse_dev_screen("agent:a1"), Some(agent.clone()));
        assert_eq!(parse_dev_screen("agent"), None);
        assert!(agent.is_detail());
        assert!(!agent.undockable());
    }

    /// EXP-746: a session gets a tab chip (several runs are open at once, and
    /// an ended one stays as a read-only transcript), but it is neither
    /// undockable — a fresh view in a second window would mean a second
    /// engine handle for one live agent — nor a LIST a detail could inherit.
    #[test]
    fn session_screens_are_detail_but_not_undockable_or_a_list() {
        let session = Screen::Session {
            session_id: "s1".into(),
        };
        assert!(session.is_detail());
        assert!(!session.undockable());
    }

    fn draft_screen(draft_id: &str, board_id: &str) -> Screen {
        Screen::IssueDraft {
            draft_id: draft_id.into(),
            board_id: board_id.into(),
            status_id: None,
        }
    }

    /// EXP-1212 (R6): a compound move held under ONE question replays in
    /// order, once; only the first held move asks.
    #[test]
    fn leave_queue_appends_and_replays_in_order_once() {
        let mut queue = LeaveQueue::default();
        assert!(queue.hold("d1", "switch_team"), "the first move asks");
        assert!(!queue.hold("d1", "set_active_board"), "a pending question absorbs it");
        assert!(!queue.hold("d1", "navigate"));
        let ask = queue.ask();
        assert!(queue.answer("d1", ask));
        assert_eq!(
            queue.take("d1"),
            vec!["switch_team", "set_active_board", "navigate"]
        );
        // Replayed once: nothing left, and the closed question's window
        // closing afterwards changes nothing.
        assert!(queue.take("d1").is_empty());
        queue.dismiss(ask);
        assert!(queue.hold("d1", "next"), "a later move asks again");
    }

    /// EXP-1212 (R6): a dismiss (Esc / ✕) drops the held moves; a stale
    /// dialog's dismiss never clears a newer question.
    #[test]
    fn leave_queue_clears_on_dismiss_only_for_the_open_question() {
        let mut queue = LeaveQueue::default();
        queue.hold("d1", 1);
        queue.hold("d1", 2);
        let ask = queue.ask();
        queue.dismiss(ask);
        assert!(!queue.holds_for("d1"));
        assert!(queue.take("d1").is_empty());

        queue.hold("d1", 3);
        let stale = ask;
        let fresh = queue.ask();
        queue.dismiss(stale);
        assert!(queue.holds_for("d1"), "a stale dismiss is a no-op");
        assert!(!queue.answer("d1", stale), "so is a stale answer");
        assert!(queue.answer("d1", fresh));
        // Answered (a Keep still saving): its window closing keeps the moves.
        queue.dismiss(fresh);
        assert_eq!(queue.take("d1"), vec![3]);
    }

    /// EXP-1272: a REOPENED draft resolves its hold as Save draft with no
    /// question (no `ask`): moves made while the save runs ride along and
    /// replay once on success; a failed save clears them (the page stays).
    #[test]
    fn leave_queue_keeps_a_reopened_draft_without_asking() {
        let mut queue = LeaveQueue::default();
        assert!(queue.hold("d1", "close_tab"), "the first move starts the save");
        assert!(!queue.hold("d1", "navigate"), "a move during the save rides along");
        assert_eq!(queue.take("d1"), vec!["close_tab", "navigate"]);
        assert!(queue.take("d1").is_empty(), "replayed once");

        assert!(queue.hold("d1", "navigate"));
        queue.clear(); // the save failed: stay with its error
        assert!(queue.take("d1").is_empty());
        assert!(queue.hold("d1", "retry"), "the next leave saves again");
    }

    /// EXP-1212 (R6): moves are keyed by the draft the question was about.
    #[test]
    fn leave_queue_never_replays_for_another_draft() {
        let mut queue = LeaveQueue::default();
        queue.hold("d1", 1);
        let ask = queue.ask();
        assert!(!queue.answer("d2", ask));
        assert!(queue.take("d2").is_empty());
        assert!(queue.holds_for("d1"));
        // A hold for another draft drops the first draft's leftovers.
        assert!(queue.hold("d2", 2));
        assert!(!queue.holds_for("d1"));
        assert_eq!(queue.take("d2"), vec![2]);
        // A cleared queue (failed answer, page gone) replays nothing.
        queue.hold("d2", 3);
        queue.clear();
        assert!(queue.take("d2").is_empty());
    }

    /// EXP-1212: only an ARMED draft page holds, and only a move that
    /// actually leaves it (a re-navigation to the same draft does not).
    #[test]
    fn holds_leave_table() {
        let draft = draft_screen("d1", "b1");
        let other_draft = draft_screen("d2", "b1");
        let issue = Screen::IssueDetail {
            issue_id: "i1".into(),
        };
        // Armed on the draft: every other target holds.
        assert!(holds_leave(true, Some(&draft), Some(&issue)));
        assert!(holds_leave(true, Some(&draft), Some(&Screen::Home)));
        assert!(holds_leave(true, Some(&draft), Some(&other_draft)));
        // Back / Forward / team switch / the cleared center.
        assert!(holds_leave(true, Some(&draft), None));
        // The same draft is not leaving.
        assert!(!holds_leave(true, Some(&draft), Some(&draft)));
        // Disarmed (no content, a Create in flight, already answered).
        assert!(!holds_leave(false, Some(&draft), Some(&issue)));
        assert!(!holds_leave(false, Some(&draft), None));
        // Not on the draft page at all: a stale arm never holds.
        assert!(!holds_leave(true, Some(&issue), Some(&Screen::Home)));
        assert!(!holds_leave(true, None, Some(&issue)));
    }

    /// EXP-1170: the board chip retargets every entry of THAT draft (screen
    /// and both stacks), and nothing else.
    #[test]
    fn retarget_draft_moves_only_that_drafts_entries() {
        let mut nav = Navigation::new();
        nav.screen = Some(draft_screen("d1", "b1"));
        nav.back_stack = vec![draft_screen("d2", "b1"), draft_screen("d1", "")];
        nav.forward_stack = vec![draft_screen("d1", "b1")];
        assert!(nav.retarget_draft("d1", "b2"));
        assert_eq!(nav.screen, Some(draft_screen("d1", "b2")));
        assert_eq!(
            nav.back_stack,
            vec![draft_screen("d2", "b1"), draft_screen("d1", "b2")]
        );
        assert_eq!(nav.forward_stack, vec![draft_screen("d1", "b2")]);
        assert!(!nav.retarget_draft("d1", "b2"), "already there");
    }

    /// EXP-1170: `replace` swaps the current screen without stacking it —
    /// Back from the filed issue lands where the draft was opened from — and
    /// forks history like any real navigation.
    #[test]
    fn replace_swaps_the_screen_without_stacking_it() {
        let board = Screen::BoardIssues {
            board_id: "b1".into(),
        };
        let draft = draft_screen("d1", "b1");
        let issue = Screen::IssueDetail {
            issue_id: "i1".into(),
        };
        let mut nav = Navigation::new();
        nav.screen = None;
        nav.back_stack.clear();
        nav.forward_stack = vec![Screen::Drafts];
        nav.advance(board.clone(), PendingOrigin::Derive, None);
        nav.advance(draft.clone(), PendingOrigin::Derive, None);
        nav.replace(issue.clone(), PendingOrigin::Derive);
        assert_eq!(nav.screen(), Some(&issue));
        assert_eq!(nav.previous_screen(), Some(&board));
        assert_eq!(nav.back_stack, vec![board.clone()]);
        assert!(nav.forward_stack.is_empty());
        assert!(matches!(nav.pending_origin, Some(PendingOrigin::Derive)));
        // A purge of the draft id leaves nothing behind in either stack.
        nav.forward_stack.push(draft.clone());
        nav.purge_history(|screen| {
            matches!(screen, Screen::IssueDraft { draft_id, .. } if draft_id == "d1")
        });
        assert!(nav.forward_stack.is_empty());
        assert_eq!(nav.back_stack, vec![board]);
    }

    /// EXP-1192: the window lands on Home; that default enters history like
    /// any screen, so Back from the first navigation returns to it — and it
    /// lends no list.
    #[test]
    fn the_default_landing_is_home() {
        assert_eq!(default_screen(true), Some(Screen::Home));
        assert_eq!(default_screen(false), Some(Screen::Home), "home, even before a board");
        let mut nav = Navigation::new();
        nav.screen = None;
        nav.back_stack.clear();
        let issue = Screen::IssueDetail {
            issue_id: "i1".into(),
        };
        nav.advance(issue.clone(), PendingOrigin::Derive, default_screen(true));
        assert_eq!(nav.previous_screen(), Some(&Screen::Home));
        assert_eq!(nav.screen(), Some(&issue));
        // Re-entering the default itself never stacks it twice.
        let mut nav = Navigation::new();
        nav.screen = None;
        nav.back_stack.clear();
        nav.advance(Screen::Home, PendingOrigin::Derive, default_screen(true));
        assert!(nav.back_stack.is_empty());
    }

    /// EXP-818: go-back parks the screen it left for go-forward; a real
    /// navigation forks history and drops the forward stack.
    #[test]
    fn forward_stack_is_browser_shaped() {
        let mut nav = Navigation::new();
        nav.screen = Some(Screen::Drafts);
        nav.back_stack.push(Screen::Chats);
        assert!(nav.can_go_back());
        assert!(!nav.can_go_forward());
        // go_back's bookkeeping
        assert_eq!(nav.step_back(), Some(Screen::Chats));
        assert_eq!(nav.screen, Some(Screen::Chats));
        assert_eq!(nav.forward_stack, vec![Screen::Drafts]);
        assert!(nav.can_go_forward());
        // go_forward's bookkeeping
        assert_eq!(nav.step_forward(), Some(Screen::Drafts));
        assert_eq!(nav.back_stack, vec![Screen::Chats]);
        assert!(!nav.can_go_forward());
        assert_eq!(nav.step_back(), Some(Screen::Chats));
        // a real navigation (navigate_inner's bookkeeping)
        nav.back_stack.push(nav.screen.take().unwrap());
        nav.screen = Some(Screen::Drafts);
        nav.forward_stack.clear();
        assert!(!nav.can_go_forward());
    }

    /// EXP-818: a purge drops matching entries from BOTH stacks — the
    /// forward stack is the same history read the other way, so purging
    /// the back stack alone left go-forward re-entering the screen.
    #[test]
    fn purge_history_covers_both_stacks() {
        let diff = Screen::IssueDetail { issue_id: "i1".into() };
        let mut nav = Navigation::new();
        nav.screen = Some(Screen::Chats);
        nav.back_stack = vec![Screen::Drafts, diff.clone(), Screen::Drafts];
        nav.forward_stack = vec![diff.clone(), Screen::Settings, diff.clone()];
        assert!(nav.purge_history(|screen| *screen == diff));
        assert_eq!(nav.back_stack, vec![Screen::Drafts, Screen::Drafts]);
        assert_eq!(nav.forward_stack, vec![Screen::Settings]);
        // the current screen is not history
        assert_eq!(nav.screen, Some(Screen::Chats));
        // idempotent: a second purge changes nothing
        assert!(!nav.purge_history(|screen| *screen == diff));
    }

    /// EXP-769/EXP-818: a closed terminal is purged from history as a whole
    /// — went back from it, then closed it: go-forward must not re-enter a
    /// `Screen::Terminal` with no tab (the ghost-chip case). `close_tab`'s
    /// predicate is plain screen equality; a `terminal::TabId` cannot be
    /// minted outside its crate, so a session screen stands in — the purge
    /// rule is screen equality either way.
    #[test]
    fn purged_terminal_is_not_re_entered_by_go_forward() {
        let terminal = Screen::Session { session_id: "s1".into() };
        let mut nav = Navigation::new();
        nav.screen = Some(terminal.clone());
        nav.back_stack = vec![Screen::Chats];
        // the user went back from the terminal …
        assert_eq!(nav.step_back(), Some(Screen::Chats));
        assert_eq!(nav.forward_stack, vec![terminal.clone()]);
        // … then closed it (close_tab's purge)
        assert!(nav.purge_history(|screen| *screen == terminal));
        assert!(!nav.can_go_forward());
        assert_eq!(nav.step_forward(), None);
        assert_eq!(nav.screen, Some(Screen::Chats));
    }

    /// EXP-771: which screens a navigation checks the undock registry for.
    /// Exactly the undockable ones: a tab-less rail page, a session and a
    /// terminal can never be in an undocked SCREEN window (a terminal has its
    /// own path), so they must not pay a registry lookup — and must never be
    /// swallowed by one either.
    #[test]
    fn only_undockable_screens_reveal_an_undocked_window() {
        assert!(reveals_undocked_window(&Screen::IssueDetail {
            issue_id: "i1".into()
        }));
        assert!(!reveals_undocked_window(&Screen::Session {
            session_id: "s1".into()
        }));
        assert!(!reveals_undocked_window(&Screen::Chats));
        assert!(!reveals_undocked_window(&Screen::Settings));
    }

    /// The rail entries and the tab-less page headers read these titles —
    /// EXP-686 split "Agents" into three, so each screen must name itself.
    #[gpui::test]
    async fn full_page_screens_carry_their_own_titles(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            assert_eq!(screen_title(&Screen::Drafts, cx), "Drafts");
            assert_eq!(screen_title(&Screen::Drafts, cx), "Drafts");
            // EXP-1170: the New issue page names itself by the contract.
            assert_eq!(screen_title(&draft_screen("d1", ""), cx), "New issue");
            assert_eq!(screen_title(&Screen::Chats, cx), "Chats");
            assert_eq!(screen_title(&Screen::Home, cx), "Home");
        });
    }

    /// EXP-1142: a pick lands beside the OTHER teams' persisted picks — one
    /// window's write must not erase what another window picked.
    #[test]
    fn merge_repo_pick_keeps_other_teams_entries() {
        let mut object = serde_json::Map::new();
        object.insert(
            LAST_REPO_BY_TEAM_KEY.to_string(),
            serde_json::json!({ "team-a": "repo-1" }),
        );
        merge_repo_pick(&mut object, "team-b", "repo-2");
        merge_repo_pick(&mut object, "team-a", "repo-3");
        assert_eq!(
            object[LAST_REPO_BY_TEAM_KEY],
            serde_json::json!({ "team-a": "repo-3", "team-b": "repo-2" })
        );
        // Absent or malformed: a fresh map, never a panic or a silent skip.
        let mut fresh = serde_json::Map::new();
        merge_repo_pick(&mut fresh, "team-a", "repo-1");
        assert_eq!(fresh[LAST_REPO_BY_TEAM_KEY], serde_json::json!({ "team-a": "repo-1" }));
        let mut broken = serde_json::Map::new();
        broken.insert(LAST_REPO_BY_TEAM_KEY.to_string(), serde_json::json!("nope"));
        merge_repo_pick(&mut broken, "team-a", "repo-1");
        assert_eq!(broken[LAST_REPO_BY_TEAM_KEY], serde_json::json!({ "team-a": "repo-1" }));
    }

    /// The seed constructors name exactly one thing each.
    /// #EXP-2124 (sidebar-menus.json `tabs.pages`): every page with an
    /// Open is a tab; a detail still is; Settings and the tool screens are
    /// not.
    #[test]
    fn pages_hold_tabs_beside_the_details() {
        for page in [
            Screen::Home,
            Screen::NeedsYou,
            Screen::Chats,
            Screen::Drafts,
            Screen::Device { device_id: "d1".into() },
            Screen::BoardIssues { board_id: "b1".into() },
            Screen::AppRun { app: "a".into() },
            Screen::App { app: "a".into() },
            Screen::DesignSystems { team_id: "t".into() },
            Screen::DesignSystem { id: "d".into() },
            Screen::DesignSystemEditor { id: "d".into() },
        ] {
            assert!(page.holds_tab() && page.is_tab_page() && !page.is_detail(), "{page:?}");
        }
        assert!(Screen::Chat { session_id: "c".into() }.holds_tab());
        assert!(Screen::IssueDetail { issue_id: "i".into() }.holds_tab());
        for none in [Screen::Settings, Screen::Files, Screen::SourceControl, draft_screen("d1", "b1")] {
            assert!(!none.holds_tab(), "{none:?}");
        }
    }

    /// #EXP-2124: a replace remembers what it replaced (Home giving way to
    /// its chat); any other screen change forgets it.
    #[test]
    fn replace_remembers_the_replaced_screen() {
        let chat = Screen::Chat { session_id: "c1".into() };
        let mut nav = Navigation::new();
        nav.screen = Some(Screen::Home);
        nav.replace(chat.clone(), PendingOrigin::Derive);
        assert_eq!(nav.replaced, Some(Screen::Home));
        nav.advance(Screen::Chats, PendingOrigin::Derive, None);
        assert_eq!(nav.replaced, None);
        nav.replace(chat, PendingOrigin::Derive);
        assert_eq!(nav.replaced, Some(Screen::Chats));
        nav.step_back();
        assert_eq!(nav.replaced, None);
    }

    #[test]
    fn chat_seed_constructors() {
        assert_eq!(ChatSeed::issues(vec!["i".into()]).issue_ids, vec!["i".to_string()]);
    }
}
