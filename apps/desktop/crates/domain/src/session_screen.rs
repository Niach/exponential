//! #EXP-1732 THE SESSION SCREEN ×4 (`packages/domain-contract/src/session-screen.ts`'s
//! twin, iOS ExpCore `SessionScreen.swift`, Android `domain/SessionScreen.kt`):
//! ONE screen for a chat, a team agent's conversation, the Assistant's and an
//! app's editor session: the header tabs per kind (with their muted counts),
//! THE `…` menu (#FEED-239: no gear), the opened item (#EXP-2295: a pushed
//! page at every width; only an app's Preview keeps the chat beside) and THE
//! session details rows. Byte-locked
//! by `fixtures/session-screen.json` (its `$comment` is the spec); pure.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

const SESSION_SCREEN_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/session-screen.json");

/// The screen's kind (`sessionScreenKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionScreenKind {
    Session,
    Agent,
    Assistant,
    App,
}

impl SessionScreenKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionScreenKind::Session => "session",
            SessionScreenKind::Agent => "agent",
            SessionScreenKind::Assistant => "assistant",
            SessionScreenKind::App => "app",
        }
    }
}

/// One header tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionScreenTab {
    Chat,
    Issues,
    Sessions,
    Results,
    Preview,
    Data,
    /// #EXP-1850: an app's Events tab.
    Events,
    Versions,
}

impl SessionScreenTab {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionScreenTab::Chat => "chat",
            SessionScreenTab::Issues => "issues",
            SessionScreenTab::Sessions => "sessions",
            SessionScreenTab::Results => "results",
            SessionScreenTab::Preview => "preview",
            SessionScreenTab::Data => "data",
            SessionScreenTab::Events => "events",
            SessionScreenTab::Versions => "versions",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "chat" => Some(SessionScreenTab::Chat),
            "issues" => Some(SessionScreenTab::Issues),
            "sessions" => Some(SessionScreenTab::Sessions),
            "results" => Some(SessionScreenTab::Results),
            "preview" => Some(SessionScreenTab::Preview),
            "data" => Some(SessionScreenTab::Data),
            "events" => Some(SessionScreenTab::Events),
            "versions" => Some(SessionScreenTab::Versions),
            _ => None,
        }
    }

    /// The tab's label (`copy.tabs[id]`).
    pub fn label(self) -> String {
        SESSION_SCREEN.copy.tabs.get(self.as_str()).cloned().unwrap_or_else(|| self.as_str().to_string())
    }
}

/// The item opened over the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionScreenOpen {
    Issue,
    Session,
    Plan,
    Settings,
    /// #EXP-2295: THE session details page.
    Details,
}

impl SessionScreenOpen {
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "issue" => Some(SessionScreenOpen::Issue),
            "session" => Some(SessionScreenOpen::Session),
            "plan" => Some(SessionScreenOpen::Plan),
            "settings" => Some(SessionScreenOpen::Settings),
            "details" => Some(SessionScreenOpen::Details),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SessionScreenOpen::Issue => "issue",
            SessionScreenOpen::Session => "session",
            SessionScreenOpen::Plan => "plan",
            SessionScreenOpen::Settings => "settings",
            SessionScreenOpen::Details => "details",
        }
    }
}

/// What the body lays out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionScreenLayout {
    Chat,
    Beside,
    Tab,
    Item,
}

/// One header tab with its muted count (`None` = no number, 0 included).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionScreenTabEntry {
    pub id: SessionScreenTab,
    pub label: String,
    pub count: Option<u64>,
    /// #EXP-1834: an empty counted tab: muted, never opened.
    pub disabled: bool,
}

/// The counted tabs' numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct SessionScreenCounts {
    pub issues: u64,
    pub sessions: u64,
    pub results: u64,
}

impl SessionScreenCounts {
    fn of(&self, id: &str) -> u64 {
        match id {
            "issues" => self.issues,
            "sessions" => self.sessions,
            "results" => self.results,
            _ => 0,
        }
    }
}

/// `sessionScreen`'s value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionScreen {
    pub tabs: Vec<SessionScreenTabEntry>,
    pub active: SessionScreenTab,
    /// The kind has a settings item (the `…`'s settings entry opens it).
    pub settings: bool,
    /// #EXP-2295: the kind has THE session details page (`open: details`).
    pub details: bool,
    pub open: Option<SessionScreenOpen>,
    /// #EXP-2295: `Beside` = an app's Preview on wide only.
    pub layout: SessionScreenLayout,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionScreenCopy {
    pub tabs: HashMap<String, String>,
    pub settings: String,
    pub back: String,
    pub separator: String,
    pub link_issue: String,
    pub status: SessionScreenStatusCopy,
    pub menu: SessionScreenMenuCopy,
    /// #NEW-49: an idle tree whose root waits (`waiting on {labels}`).
    pub waiting: String,
    /// #EXP-2295: THE session details page.
    pub details: SessionDetailsCopy,
}

/// `copy.details`: THE session details page's words.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDetailsCopy {
    pub title: String,
    pub section: String,
    pub device: String,
    pub model: String,
    pub account: String,
    pub branch: String,
    pub pull_request: String,
    pub issues: String,
    pub no_device: String,
}

/// `copy.menu`: THE `…`'s labels (settings and delete by kind).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionScreenMenuCopy {
    pub link_issue: String,
    pub publish: String,
    pub compact: String,
    pub new_conversation: String,
    pub details: String,
    pub settings: HashMap<String, String>,
    pub export: String,
    pub delete: HashMap<String, String>,
}

/// `menuIcons`: each entry's icon concept.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionScreenMenuIcons {
    pub link_issue: String,
    pub publish: String,
    pub compact: String,
    pub new_conversation: String,
    pub details: String,
    pub settings: String,
    pub export: String,
    pub delete: String,
}

/// `menuSends`: what Compact / New conversation SEND.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionScreenMenuSends {
    pub compact: String,
    pub new_conversation: String,
}

/// `copy.status`: THE tree's lowercase words.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionScreenStatusCopy {
    pub needs_input: String,
    pub working: String,
    pub queued: String,
    pub done: String,
    pub idle: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SessionScreenTestIds {
    pub tabs: String,
    pub beside: String,
    pub pane: String,
    pub issues: String,
    pub sessions: String,
    pub menu: String,
    pub details: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionScreenKindSpec {
    pub tabs: Vec<String>,
    pub settings: bool,
    pub details: bool,
    pub wide_chat_tab: bool,
    pub wide_default: String,
    /// #EXP-2295: the one tab the chat stays beside on wide (an app's Preview).
    pub beside_tab: Option<String>,
}

/// #EXP-2295: an app's Preview on wide: the chat `chat` fr (≥
/// `chat_min_width` px) : the preview `pane` fr; web switches at `breakpoint` px.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionScreenBeside {
    pub breakpoint: f32,
    pub chat: f32,
    pub pane: f32,
    pub chat_min_width: f32,
}

/// `fixtures/session-screen.json` minus its cases.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionScreenSpec {
    pub copy: SessionScreenCopy,
    pub test_ids: SessionScreenTestIds,
    pub kinds: HashMap<String, SessionScreenKindSpec>,
    pub counted: Vec<String>,
    pub legacy_tabs: HashMap<String, String>,
    pub beside: SessionScreenBeside,
    pub menu_icons: SessionScreenMenuIcons,
    pub menu_sends: SessionScreenMenuSends,
}

pub static SESSION_SCREEN: LazyLock<SessionScreenSpec> =
    LazyLock::new(|| serde_json::from_str(SESSION_SCREEN_JSON).expect("session-screen.json parses"));

fn kind_spec(kind: &str) -> &'static SessionScreenKindSpec {
    let kinds = &SESSION_SCREEN.kinds;
    kinds.get(kind).unwrap_or_else(|| kinds.get("session").expect("session-screen.json has the session kind"))
}

/// The screen's kind from its ROOT session (an app wins over its agent).
pub fn session_screen_kind(agent_id: Option<&str>, app_id: Option<&str>, assistant: bool) -> SessionScreenKind {
    let present = |id: Option<&str>| id.is_some_and(|id| !id.is_empty());
    if present(app_id) {
        SessionScreenKind::App
    } else if present(agent_id) {
        if assistant {
            SessionScreenKind::Assistant
        } else {
            SessionScreenKind::Agent
        }
    } else {
        SessionScreenKind::Session
    }
}

/// The header's subtitle: `status · device · trigger`, blanks dropped.
pub fn session_screen_subtitle(status: Option<&str>, device: Option<&str>, trigger: Option<&str>) -> String {
    [status, device, trigger]
        .into_iter()
        .map(|part| part.unwrap_or("").trim())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(SESSION_SCREEN.copy.separator.as_str())
}

/// The kind's tabs (no counts).
pub fn session_screen_tabs(kind: &str) -> Vec<SessionScreenTab> {
    kind_spec(kind).tabs.iter().filter_map(|id| SessionScreenTab::parse(id)).collect()
}

/// Whether the kind has a settings item (`open: settings`).
pub fn session_screen_has_settings(kind: &str) -> bool {
    kind_spec(kind).settings
}

/// #EXP-2295: whether the kind has THE session details page.
pub fn session_screen_has_details(kind: &str) -> bool {
    kind_spec(kind).details
}

/// THE algorithm (`sessionScreen`).
pub fn session_screen(
    kind: &str,
    wide: bool,
    requested: Option<&str>,
    open: Option<&str>,
    counts: SessionScreenCounts,
    // #EXP-2999: an app with no version yet: its wide Preview is the chat alone.
    blank: bool,
) -> SessionScreen {
    let spec = kind_spec(kind);
    let counted = &SESSION_SCREEN.counted;
    // #EXP-1834: a counted tab with nothing in it is disabled, never opened.
    let empty = |id: &str| counted.iter().any(|c| c == id) && counts.of(id) == 0;
    // #FEED-271: a kind with ONE tab (an agent, the Assistant) shows no strip.
    let tabs: Vec<SessionScreenTabEntry> = spec
        .tabs
        .iter()
        .filter(|_| spec.tabs.len() > 1)
        // #FEED-239: an app's chat is the pinned left pane on wide.
        .filter(|id| !(wide && !spec.wide_chat_tab && id.as_str() == "chat"))
        .filter_map(|id| {
            let tab = SessionScreenTab::parse(id)?;
            let value = if counted.iter().any(|c| c == id) { counts.of(id) } else { 0 };
            Some(SessionScreenTabEntry {
                id: tab,
                label: tab.label(),
                count: (value > 0).then_some(value),
                disabled: empty(id),
            })
        })
        .collect();
    let req = requested.map(|requested| {
        SESSION_SCREEN.legacy_tabs.get(requested).map(String::as_str).unwrap_or(requested)
    });
    let mut open = open.and_then(SessionScreenOpen::parse);
    if open.is_none() && req == Some("settings") {
        open = Some(SessionScreenOpen::Settings);
    }
    if open == Some(SessionScreenOpen::Settings) && !spec.settings {
        open = None;
    }
    if open == Some(SessionScreenOpen::Details) && !spec.details {
        open = None;
    }
    // ACTIVE FOLLOWS THE OPENED ITEM: a session = Sessions, an issue = Issues.
    let follows = match open {
        Some(SessionScreenOpen::Session) => Some("sessions"),
        Some(SessionScreenOpen::Issue) => Some("issues"),
        _ => None,
    };
    let active_id = match (follows, req) {
        (Some(follows), _) if spec.tabs.iter().any(|tab| tab == follows) => follows,
        (_, Some(req)) if spec.tabs.iter().any(|tab| tab == req) && !empty(req) => req,
        _ if wide => spec.wide_default.as_str(),
        _ => "chat",
    };
    let active = SessionScreenTab::parse(active_id).unwrap_or(SessionScreenTab::Chat);
    // #EXP-2295: ONE pane at every width; an app's Preview on wide is the one beside.
    let layout = if open.is_some() {
        SessionScreenLayout::Item
    } else if active == SessionScreenTab::Chat {
        SessionScreenLayout::Chat
    } else if wide && spec.beside_tab.as_deref() == Some(active.as_str()) {
        if blank { SessionScreenLayout::Chat } else { SessionScreenLayout::Beside }
    } else {
        SessionScreenLayout::Tab
    };
    SessionScreen {
        tabs,
        active,
        settings: spec.settings,
        details: spec.details,
        open,
        layout,
    }
}

/// #EXP-2295 (`detailsCases`): one row of THE session details page's
/// Session band.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionDetailsRow {
    /// `device` | `model` | `account` | `branch` | `pullRequest`.
    pub id: &'static str,
    pub label: String,
    pub value: String,
}

/// `sessionDetailsRows`'s input (`None`/blank = not set).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionDetailsInput<'a> {
    pub device: Option<&'a str>,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub account: Option<&'a str>,
    pub branch: Option<&'a str>,
    /// THE guide pull request: its number and state word.
    pub pull_request: Option<(u64, Option<&'a str>)>,
}

/// #EXP-2295: device always, then model (· effort), account, branch and
/// the pull request when set.
pub fn session_details_rows(input: SessionDetailsInput<'_>) -> Vec<SessionDetailsRow> {
    let copy = &SESSION_SCREEN.copy.details;
    let sep = SESSION_SCREEN.copy.separator.as_str();
    let trim = |value: Option<&str>| value.unwrap_or("").trim().to_string();
    let row = |id: &'static str, label: &str, value: String| SessionDetailsRow { id, label: label.to_string(), value };
    let device = trim(input.device);
    let mut rows = vec![row("device", &copy.device, if device.is_empty() { copy.no_device.clone() } else { device })];
    let model = trim(input.model);
    if !model.is_empty() {
        let effort = trim(input.effort);
        rows.push(row("model", &copy.model, if effort.is_empty() { model } else { format!("{model}{sep}{effort}") }));
    }
    let account = trim(input.account);
    if !account.is_empty() {
        rows.push(row("account", &copy.account, account));
    }
    let branch = trim(input.branch);
    if !branch.is_empty() {
        rows.push(row("branch", &copy.branch, branch));
    }
    if let Some((number, state)) = input.pull_request {
        let state = trim(state);
        let value = if state.is_empty() { format!("#{number}") } else { format!("#{number}{sep}{state}") };
        rows.push(row("pullRequest", &copy.pull_request, value));
    }
    rows
}

/// One entry of THE `…` (`sessionScreenMenu`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionScreenMenuEntry {
    LinkIssue,
    Publish,
    Compact,
    NewConversation,
    /// #EXP-2295: THE session details page.
    Details,
    Settings,
    Export,
    Delete,
    Separator,
}

/// `sessionScreenMenu`'s input.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionScreenMenuInput<'a> {
    pub kind: &'a str,
    /// Phones: an app's Publish moves into the menu.
    pub phone: bool,
    /// The viewer may steer the conversation (Compact / New conversation).
    pub member: bool,
    /// #EXP-1834: the viewer may link issues (a member; never an app).
    pub link_issue: bool,
    /// The viewer may open the kind's settings.
    pub settings: bool,
    /// An app the viewer may publish.
    pub publish: bool,
    /// An app with a version.
    pub export: bool,
    /// A chat the viewer may delete / an app the viewer manages.
    pub delete: bool,
}

/// #FEED-239: THE `…` of every kind (`menuCases`): groups in order, a
/// `Separator` between non-empty ones: link an issue (not an app) · publish (an app on a phone) ·
/// compact + new conversation (not a chat) · details (#EXP-2295) + settings · export + delete.
pub fn session_screen_menu(input: SessionScreenMenuInput<'_>) -> Vec<SessionScreenMenuEntry> {
    use SessionScreenMenuEntry as E;
    let spec = kind_spec(input.kind);
    let app = input.kind == "app";
    let conversation = input.kind != "session" && SESSION_SCREEN.kinds.contains_key(input.kind);
    let mut tail = Vec::new();
    if app && input.export {
        tail.push(E::Export);
    }
    if input.delete {
        tail.push(E::Delete);
    }
    let links = matches!(input.kind, "session" | "agent" | "assistant");
    let groups: [Vec<E>; 5] = [
        if links && input.link_issue { vec![E::LinkIssue] } else { vec![] },
        if app && input.phone && input.publish { vec![E::Publish] } else { vec![] },
        if conversation && input.member { vec![E::Compact, E::NewConversation] } else { vec![] },
        spec.details
            .then_some(E::Details)
            .into_iter()
            .chain((spec.settings && input.settings).then_some(E::Settings))
            .collect(),
        tail,
    ];
    let mut out = Vec::new();
    for group in groups {
        if group.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(E::Separator);
        }
        out.extend(group);
    }
    out
}

/// #EXP-2295: `entries` without `entry`, the separators tidied (none
/// leading, trailing or doubled): an agent with no conversation yet has no
/// session to detail.
pub fn without_entry(entries: &[SessionScreenMenuEntry], entry: SessionScreenMenuEntry) -> Vec<SessionScreenMenuEntry> {
    let mut out: Vec<SessionScreenMenuEntry> = Vec::new();
    for item in entries.iter().copied().filter(|item| *item != entry) {
        if item == SessionScreenMenuEntry::Separator
            && out.last().is_none_or(|last| *last == SessionScreenMenuEntry::Separator)
        {
            continue;
        }
        out.push(item);
    }
    if out.last() == Some(&SessionScreenMenuEntry::Separator) {
        out.pop();
    }
    out
}

/// A menu entry's label for the kind (settings and delete read by kind).
pub fn session_screen_menu_label(kind: &str, entry: SessionScreenMenuEntry) -> String {
    use SessionScreenMenuEntry as E;
    let copy = &SESSION_SCREEN.copy.menu;
    match entry {
        E::LinkIssue => copy.link_issue.clone(),
        E::Publish => copy.publish.clone(),
        E::Compact => copy.compact.clone(),
        E::NewConversation => copy.new_conversation.clone(),
        E::Details => copy.details.clone(),
        E::Settings => copy.settings.get(kind).or_else(|| copy.settings.get("agent")).cloned().unwrap_or_default(),
        E::Export => copy.export.clone(),
        E::Delete => copy.delete.get(kind).or_else(|| copy.delete.get("session")).cloned().unwrap_or_default(),
        E::Separator => String::new(),
    }
}

/// #EXP-2109 (header-actions.json `headerMenu`): the `…` of a header (an
/// agent chat's; #EXP-2239: no + any more, New conversation stays).
pub fn header_session_menu(entries: &[SessionScreenMenuEntry]) -> Vec<SessionScreenMenuEntry> {
    crate::header_actions::header_menu_by(entries, |entry| match entry {
        SessionScreenMenuEntry::NewConversation => "newConversation",
        SessionScreenMenuEntry::Separator => SEPARATOR_ID,
        _ => "",
    })
}

const SEPARATOR_ID: &str = "separator";

/// A menu entry's icon concept (`menuIcons`; the separator has none).
pub fn session_screen_menu_icon(entry: SessionScreenMenuEntry) -> &'static str {
    use SessionScreenMenuEntry as E;
    let icons = &SESSION_SCREEN.menu_icons;
    match entry {
        E::LinkIssue => icons.link_issue.as_str(),
        E::Publish => icons.publish.as_str(),
        E::Compact => icons.compact.as_str(),
        E::NewConversation => icons.new_conversation.as_str(),
        E::Details => icons.details.as_str(),
        E::Settings => icons.settings.as_str(),
        E::Export => icons.export.as_str(),
        E::Delete => icons.delete.as_str(),
        E::Separator => "",
    }
}

/// One session of the tree for `session_screen_status`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionScreenStatusInput {
    /// #FEED-257: the session's id (absent = "").
    #[serde(default)]
    pub id: String,
    pub status: String,
    #[serde(default)]
    pub busy: bool,
    pub needs_input: bool,
    /// #FEED-257: its `blocked.kind` (a wall or a watchdog flag; None = none).
    #[serde(default)]
    pub blocked: Option<String>,
    /// #FEED-263: its `blocked.resumeSince` is set (its device came back).
    #[serde(default)]
    pub resumed: bool,
    /// #FEED-263: its device's name (a wall's `{device}`; None = none).
    #[serde(default)]
    pub device: Option<String>,
    /// The tree's root.
    pub root: bool,
}

/// #FEED-263 (TS `sessionWall` over a status input): the wall it sits
/// behind (chat-list.json `copy.walls`), None otherwise.
fn input_wall(session: &SessionScreenStatusInput) -> Option<&str> {
    if session.status == "ended" || !session.needs_input {
        return None;
    }
    let kind = session.blocked.as_deref().filter(|kind| !kind.is_empty())?;
    if !crate::session_tree::CHATS_LIST.copy.walls.contains_key(kind) {
        return None;
    }
    if kind == "device_offline" && session.resumed {
        return None;
    }
    Some(kind)
}

/// #FEED-263 (`sessionScreenWall`, `wallStatusCases`): the first walled
/// session (a child first, then the root) and its words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionScreenWall {
    pub id: String,
    pub kind: String,
    pub text: String,
}

pub fn session_screen_wall(sessions: &[SessionScreenStatusInput]) -> Option<SessionScreenWall> {
    let walled: Vec<&SessionScreenStatusInput> = sessions.iter().filter(|session| input_wall(session).is_some()).collect();
    let session = walled.iter().find(|session| !session.root).or_else(|| walled.iter().find(|session| session.root))?;
    let kind = input_wall(session)?;
    Some(SessionScreenWall {
        id: session.id.clone(),
        kind: kind.to_string(),
        text: crate::session_tree::chat_wall_text(kind, session.device.as_deref()).unwrap_or_else(|| kind.to_string()),
    })
}

/// #FEED-257: one waiting card of the chat (`chatPendingAsks`, Conversation order).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionScreenAsk {
    pub id: String,
    pub session_id: String,
    pub kind: SessionScreenAskKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionScreenAskKind {
    Plan,
    Question,
}

/// #FEED-257: what the needs-input line opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionScreenWaitingOpen {
    Plan,
    Card,
    Session,
    Chat,
}

/// #FEED-257: THE waiting item (`{open, id}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionScreenWaiting {
    pub open: SessionScreenWaitingOpen,
    pub id: String,
}

/// #FEED-257 (`sessionScreenWaiting`, `waitingCases`): THE waiting item: the
/// first ask, else the first flagged non-root session that waits, else the
/// root's own flag, else None (a stale `needsInput` with nothing to open is
/// nothing).
pub fn session_screen_waiting(
    sessions: &[SessionScreenStatusInput],
    asks: &[SessionScreenAsk],
) -> Option<SessionScreenWaiting> {
    if let Some(ask) = asks.first() {
        let open = match ask.kind {
            SessionScreenAskKind::Plan => SessionScreenWaitingOpen::Plan,
            SessionScreenAskKind::Question => SessionScreenWaitingOpen::Card,
        };
        return Some(SessionScreenWaiting { open, id: ask.id.clone() });
    }
    let flagged: Vec<&SessionScreenStatusInput> = sessions
        .iter()
        // #FEED-263: a wall never waits (no answer in the chat lifts it).
        .filter(|session| {
            session.status != "ended" && session.needs_input && session.blocked.is_some() && input_wall(session).is_none()
        })
        .collect();
    if let Some(child) = flagged.iter().find(|session| !session.root) {
        return Some(SessionScreenWaiting { open: SessionScreenWaitingOpen::Session, id: child.id.clone() });
    }
    flagged
        .iter()
        .find(|session| session.root)
        .map(|root| SessionScreenWaiting { open: SessionScreenWaitingOpen::Chat, id: root.id.clone() })
}

/// THE tree's status word (`sessionScreenStatus`, `statusCases`): needs
/// input (#FEED-257: only while something waits, [`session_screen_waiting`])
/// > working > the wall's words (#FEED-263 [`session_screen_wall`]) >
/// queued (the root) > done (the root ended) > idle.
pub fn session_screen_status(sessions: &[SessionScreenStatusInput], asks: &[SessionScreenAsk]) -> String {
    session_screen_status_waiting(sessions, asks, None)
}

/// [`session_screen_status`] with #NEW-49's `waiting` (the root's
/// `session_tree::session_waiting`, `waitingStatusCases`): an idle tree
/// reads `waiting on …`.
pub fn session_screen_status_waiting(
    sessions: &[SessionScreenStatusInput],
    asks: &[SessionScreenAsk],
    waiting: Option<&str>,
) -> String {
    let words = &SESSION_SCREEN.copy.status;
    let live: Vec<&SessionScreenStatusInput> = sessions.iter().filter(|session| session.status != "ended").collect();
    let root = sessions.iter().find(|session| session.root);
    if session_screen_waiting(sessions, asks).is_some() {
        return words.needs_input.clone();
    }
    if live.iter().any(|session| session.busy) {
        return words.working.clone();
    }
    if let Some(wall) = session_screen_wall(sessions) {
        return wall.text;
    }
    match root.map(|root| root.status.as_str()) {
        Some("queued") => words.queued.clone(),
        Some("ended") => words.done.clone(),
        _ => match waiting.filter(|waiting| !waiting.is_empty()) {
            Some(waiting) => SESSION_SCREEN.copy.waiting.replacen("{labels}", waiting, 1),
            None => words.idle.clone(),
        },
    }
}

/// TONE ×4 (`sessionScreenTone`): the subtitle wears apps.json
/// `editorHeader`'s tones: attention (the needs-input amber) while the word
/// is needs input (an app also while its device part is `noDeviceOnline`),
/// active while working or queued, else muted.
pub fn session_screen_tone(status: &str, offline: bool) -> crate::apps::EditorHeaderTone {
    use crate::apps::EditorHeaderTone;
    let words = &SESSION_SCREEN.copy.status;
    if status == words.needs_input || offline {
        EditorHeaderTone::Attention
    } else if status == words.working || status == words.queued {
        EditorHeaderTone::Active
    } else {
        EditorHeaderTone::Muted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(SESSION_SCREEN_JSON).unwrap()
    }

    #[test]
    fn the_spec_parses() {
        assert_eq!(SESSION_SCREEN.test_ids.details, "session-details");
        assert_eq!(session_screen_menu_icon(SessionScreenMenuEntry::Details), "ui-info");
        assert!(session_screen_has_details("agent"));
        assert!(!session_screen_has_details("app"));
        assert_eq!(SESSION_SCREEN.test_ids.menu, "session-menu");
        assert_eq!(SESSION_SCREEN.copy.settings, "Settings");
        assert_eq!(SESSION_SCREEN.menu_sends.compact, "/compact");
        assert_eq!(SESSION_SCREEN.menu_sends.new_conversation, "/new");
        assert!(session_screen_has_settings("agent"));
        assert!(!session_screen_has_settings("session"));
        assert_eq!(session_screen_menu_label("app", SessionScreenMenuEntry::Settings), "App settings");
        assert_eq!(session_screen_menu_label("session", SessionScreenMenuEntry::Delete), "Delete");
        assert_eq!(session_screen_menu_icon(SessionScreenMenuEntry::Settings), "nav-settings");
        assert_eq!(session_screen_tabs("bogus"), session_screen_tabs("session"));
        // #EXP-1850: an app's tabs, Events after Data.
        assert_eq!(
            session_screen_tabs("app"),
            [SessionScreenTab::Chat, SessionScreenTab::Preview, SessionScreenTab::Data, SessionScreenTab::Events, SessionScreenTab::Versions]
        );
    }

    #[test]
    fn cases_match_the_fixture() {
        let cases = fixture()["cases"].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let counts: SessionScreenCounts = serde_json::from_value(input["counts"].clone()).unwrap();
            let actual = session_screen(
                input["kind"].as_str().unwrap(),
                input["wide"].as_bool().unwrap(),
                input["requested"].as_str(),
                input["open"].as_str(),
                counts,
                input["blank"].as_bool().unwrap_or(false),
            );
            assert_eq!(serde_json::to_value(&actual).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn without_entry_tidies_the_separators() {
        use SessionScreenMenuEntry as E;
        assert_eq!(
            without_entry(&[E::LinkIssue, E::Separator, E::Details, E::Separator, E::Delete], E::Details),
            [E::LinkIssue, E::Separator, E::Delete]
        );
        assert_eq!(without_entry(&[E::Compact, E::Separator, E::Details], E::Details), [E::Compact]);
    }

    #[test]
    fn details_cases_match_the_fixture() {
        let cases = fixture()["detailsCases"].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let pr = &input["pullRequest"];
            let actual = session_details_rows(SessionDetailsInput {
                device: input["device"].as_str(),
                model: input["model"].as_str(),
                effort: input["effort"].as_str(),
                account: input["account"].as_str(),
                branch: input["branch"].as_str(),
                pull_request: pr["number"].as_u64().map(|number| (number, pr["state"].as_str())),
            });
            assert_eq!(serde_json::to_value(&actual).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn menu_cases_match_the_fixture() {
        let cases = fixture()["menuCases"].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let flag = |key: &str| input[key].as_bool().unwrap();
            let actual = session_screen_menu(SessionScreenMenuInput {
                kind: input["kind"].as_str().unwrap(),
                phone: flag("phone"),
                member: flag("member"),
                link_issue: flag("linkIssue"),
                settings: flag("settings"),
                publish: flag("publish"),
                export: flag("export"),
                delete: flag("delete"),
            });
            assert_eq!(serde_json::to_value(&actual).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn kind_cases_match_the_fixture() {
        let cases = fixture()["kindCases"].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let actual = session_screen_kind(
                input["agentId"].as_str(),
                input["appId"].as_str(),
                input["assistant"].as_bool().unwrap(),
            );
            assert_eq!(serde_json::to_value(actual).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn subtitle_cases_match_the_fixture() {
        let cases = fixture()["subtitleCases"].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let actual =
                session_screen_subtitle(input["status"].as_str(), input["device"].as_str(), input["trigger"].as_str());
            assert_eq!(actual, case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn status_cases_match_the_fixture() {
        let cases = fixture()["statusCases"].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        for case in cases {
            let input: Vec<SessionScreenStatusInput> = serde_json::from_value(case["input"].clone()).unwrap();
            let asks: Vec<SessionScreenAsk> =
                serde_json::from_value(case.get("asks").cloned().unwrap_or(Value::Array(vec![]))).unwrap();
            assert_eq!(session_screen_status(&input, &asks), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn waiting_cases_match_the_fixture() {
        let cases = fixture()["waitingCases"].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        for case in cases {
            let sessions: Vec<SessionScreenStatusInput> = serde_json::from_value(case["sessions"].clone()).unwrap();
            let asks: Vec<SessionScreenAsk> = serde_json::from_value(case["asks"].clone()).unwrap();
            let actual = session_screen_waiting(&sessions, &asks);
            assert_eq!(serde_json::to_value(&actual).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn wall_status_cases_match_the_fixture() {
        let cases = fixture()["wallStatusCases"].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        for case in cases {
            let sessions: Vec<SessionScreenStatusInput> = serde_json::from_value(case["sessions"].clone()).unwrap();
            let actual = session_screen_wall(&sessions);
            assert_eq!(serde_json::to_value(&actual).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn waiting_status_cases_match_the_fixture() {
        let cases = fixture()["waitingStatusCases"].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        for case in cases {
            let input: Vec<SessionScreenStatusInput> = serde_json::from_value(case["input"]["sessions"].clone()).unwrap();
            let waiting = case["input"]["waiting"].as_str();
            assert_eq!(
                session_screen_status_waiting(&input, &[], waiting),
                case["expected"].as_str().unwrap(),
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn tone_follows_the_word() {
        use crate::apps::EditorHeaderTone::{Active, Attention, Muted};
        let words = &SESSION_SCREEN.copy.status;
        assert_eq!(session_screen_tone(&words.needs_input, false), Attention);
        assert_eq!(session_screen_tone(&words.working, false), Active);
        assert_eq!(session_screen_tone(&words.queued, false), Active);
        assert_eq!(session_screen_tone(&words.done, false), Muted);
        assert_eq!(session_screen_tone(&words.idle, false), Muted);
        assert_eq!(session_screen_tone(&words.idle, true), Attention);
    }
}
