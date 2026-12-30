//! EXP-772/EXP-825 — HOME (`Screen::Home`), the desktop twin of the web
//! `t/$teamSlug/agent` route. Its composer is THE launcher: the one place a
//! session starts, on this machine or another. Every play button opens it
//! with a [`navigation::ChatSeed`] (a seed with a subject in a dialog).
//!
//! One wide rounded composer, vertically centred:
//!
//! ```text
//! ┌───────────────────────────────────────────────┐
//! │ [EXP-42 ✕] [EXP-43 ✕]      ← subject chips     │  OR one action chip
//! │ [the action's pick inputs]                     │
//! │ the mention field (@ members, # issues, :emoji)│
//! │ [pending images]                               │
//! │ +                                          (↑) │
//! └───────────────────────────────────────────────┘
//!  Device ▾ · Account ▾ · Model ▾ · Plan ○ · Repository ▾
//! ```
//!
//! EXP-1249: the "+" is the composer's ONE tool — a menu (Implement issue ›,
//! Add file or image | Effort › |
//! MCP servers ›, Computer use). #EXP-1734: no Subagents › row (subagents
//! run on the session's model).
//!
//! **Subject by swap** (decision 2026-09-10): issue chips OR one action chip
//! OR (NEW-3) one agent chip. Picking one kind while another is picked
//! replaces it. An AGENT subject (Message an agent › in the "+") hides the
//! options line, the submit reads `Send`, and the send goes into the
//! caller's DM with the agent, whose conversation then opens. **Free text** is the prompt with no subject and optional additional
//! instructions beside one. **Images** ride as attachments, uploaded to the
//! team route before the session exists.
//!
//! EXP-1294: a start is ONE `sessions.send` — a new root in the ACTIVE team
//! on the picked device (this machine or another), linking 1..N issues or
//! naming an action. The hosting device picks the row up from its shapes
//! ([`crate::session_pickup`]); the page lands on the new root
//! (`Screen::Chat`) the moment the send answers, a dialog closes and lands
//! its opener there.
//!
//! FEED-100: the page wears the DAWN — the faint brand mark's top half over
//! the composer — and nothing else of its own: no greeting, no history
//! button. While the team has no board the Getting started block follows
//! the composer.
//!
//! EXP-1271: after Start the send goes pending and the card's options line
//! becomes the STARTING row (the mark, "Starting on <device>", elapsed)
//! until the send answers, or the 30 s timeout toast offers Retry.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::picker::search_list;
use std::rc::Rc;

use gpui::{
    div, px, AnyElement, App, AppContext as _, ClickEvent, Entity,
    FocusHandle, Focusable, InteractiveElement as _, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription,
    Window,
};
use gpui::prelude::FluentBuilder as _;
use gpui_component::input::{self as input, InputEvent, TextareaState};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{
    h_flex, v_flex, ActiveTheme as _, Disableable as _, ElementExt as _, Icon, Sizable as _,
};
use sync::Store;

use coding::LaunchOptions;

use crate::action_run::{self, ActionRepoRow};
use crate::chat_launch::{self, RepoState, StartSubject, SubjectKind};
use crate::coding_flow::{self, CodingHub};
use crate::composer_images::{self, PendingImages};
use domain::composer_send::ComposerContent;
use crate::device_readiness;
use crate::icons::registry;
use crate::picker::issue_picker::{self, IssueRow};
use crate::launch_options::{self, LaunchOptionsSection};
use crate::mention_input::MentionInput;
use crate::navigation::{self, ChatSeed, Navigation, Screen};
use crate::queries;
use crate::home_greeting;
use crate::surface::{glass_pill, PillMode, PillSize};

// #EXP-2696: THE New composer's half of this view (tabs, team filter, the
// Issue tab, the `new:` draft's state).
#[path = "chat_screen_new.rs"]
pub(crate) mod new_host;

/// The page's one field: wide, rounded, Enter sends and Shift+Enter breaks a
/// line — the steer composer's rhythm, on a page with nothing else on it.
const PROMPT_MAX_W: f32 = 640.;

/// EXP-1155: the subject band's cap — about three rows of issue chips; past
/// it the band scrolls on its own.
const CHIPS_MAX_H: f32 = 88.;
/// EXP-1551 (web launch-headline.tsx `gap-x-2 gap-y-1.5`): the headline
/// row's gaps between the verb and the chips, across and down.
const HEADLINE_GAP_X: f32 = 8.;
const HEADLINE_GAP_Y: f32 = 6.;
/// EXP-1551 (web subject-chips.tsx `max-w-[20rem]`): a subject chip's cap.
const SUBJECT_CHIP_MAX_W: f32 = 320.;

/// FEED-100 (EXP-1249's mark, restored): the DAWN above the page's composer
/// column — the brand mark's edge, the half of it that shows (a clip of half
/// its height, the logo aligned to the clip's top) and its ink (the
/// foreground at ~2.5%). It stands on the card, no gap (EXP-1314); every
/// client draws the same (web `HomeDawn`, iOS `HomeDawn`, Android
/// `AgentHomeDawn`).
const PAGE_MARK_SIZE: f32 = 440.;
const PAGE_MARK_ALPHA: f32 = 0.025;
/// The share of the mark's height the dawn shows (its top half).
const PAGE_MARK_SHOWN: f32 = 0.5;

/// #LOGS-5: start the dawn mark's raster at app start (see `dawn_mark`).
pub(crate) fn warm_dawn(cx: &App) {
    crate::dawn_mark::warm(PAGE_MARK_SIZE, PAGE_MARK_SHOWN, cx);
}
/// How many slices the half mark's fade is painted in (gpui has no mask).
const PAGE_MARK_FADE_STEPS: usize = 12;

/// EXP-1249: the composer "+" menu's words (web `launch-composer.tsx`'s
/// menu, the styleguide `menu` entry's composer specimen).
pub(crate) const PLUS_TOOLTIP: &str = "Add";
pub(crate) const MENU_IMPLEMENT_ISSUE: &str = "Issue";
/// #EXP-1434: the team's prompts (the `/` menu's, also a "+" row).
pub(crate) const MENU_PROMPTS: &str = "Prompts";
/// #EXP-1715: the Assistant's Teams pick.
pub(crate) const MENU_ADD_FILE: &str = "Photo or file";
pub(crate) const MENU_DEVICE: &str = "Device";
pub(crate) const MENU_ACCOUNT: &str = "Account";
pub(crate) const MENU_MODEL: &str = "Model";
pub(crate) const MENU_REPOSITORY: &str = "Repository";
/// #EXP-2772: a new session's design system (composer-menu.json `design-system`).
pub(crate) const MENU_DESIGN_SYSTEM: &str = "Design";
pub(crate) const MENU_MCP_SERVERS: &str = "MCP servers";
pub(crate) const MENU_COMPUTER_USE: &str = "Computer use";

/// The issue picker footer's submit (fixture `testIds.implementSubmit`).
pub(crate) const IMPLEMENT_SUBMIT_ID: &str = "agent-composer-implement";

/// The fixture's `implementButton`: "Implement 1 issue" / "Implement {n}
/// issues". It only closes the picker — the picks already are the subject.
pub(crate) fn implement_button_label(count: usize) -> String {
    if count == 1 {
        "Implement 1 issue".to_string()
    } else {
        format!("Implement {count} issues")
    }
}

/// EXP-1249: how tall the "+" menu may grow, for the side-with-room fit.
const PLUS_MENU_WANTED_HEIGHT: f32 = 360.;

/// EXP-1249: the searchable picker a "+" menu row opens, anchored to the +
/// (SLOP-28: Implement issue › is a submenu now, THE search
/// list inside the menu).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ComposerPicker {
    McpServers,
    /// #EXP-1660: "+" › Skills, THE skills multi picker.
    Skills,
}

/// EXP-484/747 B7: a machine's `agent_accounts` payload off its SYNCED row —
/// which login each agent CLI runs as there, and its account profiles. Empty
/// for a row that never reported (an older build, or one that has not beaten
/// yet): the Account pin then has nothing to offer and hides.
pub(crate) fn device_agent_status(
    row_id: &str,
    cx: &App,
) -> (
    coding::agent_accounts::AgentAccounts,
    coding::agent_usage::AgentUsageMap,
) {
    if row_id.is_empty() {
        return Default::default();
    }
    let collections = Store::global(cx).collections();
    let devices = collections.devices.read(cx);
    let Some(row) = devices.iter().find(|row| row.id == row_id) else {
        return Default::default();
    };
    (
        crate::device_settings::parse_agent_map::<coding::agent_accounts::AgentAccount>(
            row.agent_accounts.as_ref(),
        ),
        // EXP-992: the ACTIVE login's numbers still ride the pre-profile
        // slot, which is what the account picker's bars fall back to.
        crate::device_settings::parse_agent_map::<coding::agent_usage::AgentUsage>(
            row.agent_usage.as_ref(),
        ),
    )
}

/// EXP-696: what the launch cluster seeds from for `device` (`None` = this
/// IDE: the local doctor and hub). #EXP-1729: an app editor's composer seeds
/// its Account and Model the same way.
pub(crate) fn remote_defaults(device: &queries::LaunchDevice, cx: &App) -> Option<launch_options::RemoteDefaults> {
    // #EXP-2919: beside the computer's service "this computer" is its row.
    if device.is_own && (device.row_id.is_empty() || crate::ede_component::Role::current().is_device()) {
        return None;
    }
    let (accounts, usage) = device_agent_status(&device.row_id, cx);
    Some(launch_options::RemoteDefaults {
        agents: device.agents.clone(),
        acp_agents: device.acp_agents.clone(),
        settings: device.defaults.clone(),
        accounts,
        usage,
        computer_use_offered: device.computer_use_offered,
        local: device.local.clone(),
    })
}

/// The checked issues and everything their launch needs.
struct IssueSubject {
    /// The picker's pool (open team issues + the seeded ones).
    rows: Rc<Vec<IssueRow>>,
    checked: HashSet<String>,
    /// issue id → probe state (LAZY: only checked issues probe).
    repos: HashMap<String, RepoState>,
}

/// The picked saved prompt (NEW-2: prompts replaced actions; no inputs).
struct ActionSubject {
    action_id: String,
}

/// EXP-868: what [`ChatScreenView::team_pool`] is valid for.
#[derive(Clone, PartialEq, Eq)]
struct TeamPoolKey {
    team_id: String,
    issues: u64,
    boards: u64,
    issue_statuses: u64,
}

/// What the composer is about to start — chips OR chip, never both.
enum Subject {
    None,
    Issues(IssueSubject),
    Action(ActionSubject),
}

/// S-3 (composer-home.json `agentRow.subjectCases`): the agent row's pick
/// once `subject` became the subject: issues or a prompt = a launch, so
/// Temporary session; no subject keeps `current`.
fn agent_pick_after_subject(subject: &Subject, current: Option<&str>) -> Option<String> {
    domain::composer_agent_row::pick_for_subject(row_subject_kind(subject), current)
}

/// The subject as the agent row's rules read it.
fn row_subject_kind(subject: &Subject) -> domain::composer_agent_row::ComposerSubjectKind {
    use domain::composer_agent_row::ComposerSubjectKind as K;
    match subject {
        Subject::Issues(_) => K::Issues,
        Subject::Action(_) => K::Prompt,
        Subject::None => K::Other,
    }
}

/// EXP-1450 (`agentRow.pickCases`): a tap on the agent row. It moves ONLY
/// the pick: issue chips always stay (a picked agent gets them forwarded as
/// the send's `issueIds`); a prompt subject goes when an AGENT is picked (a
/// prompt starts a new root, never a message to an agent). Returns whether
/// the subject was dropped.
fn apply_row_pick(subject: &mut Subject, agent_pick: &mut Option<String>, pick: String) -> bool {
    let keeps = domain::composer_agent_row::pick_keeps_subject(row_subject_kind(subject), &pick);
    *agent_pick = Some(pick);
    if !keeps {
        *subject = Subject::None;
    }
    !keeps
}

/// EXP-1450: the issue ids a to-agent send forwards (`issueIds`, the web
/// `buildSendInput` agent arm), in the picker's order.
fn forwarded_issue_ids(subject: &Subject) -> Vec<String> {
    match subject {
        Subject::Issues(issues) => issues
            .rows
            .iter()
            .filter(|row| issues.checked.contains(&row.issue_id))
            .map(|row| row.issue_id.clone())
            .collect(),
        _ => Vec::new(),
    }
}

/// EXP-1686: the forwarded issues' identifiers, in [`forwarded_issue_ids`]' order.
fn forwarded_issue_identifiers(subject: &Subject) -> Vec<String> {
    match subject {
        Subject::Issues(issues) => issues
            .rows
            .iter()
            .filter(|row| issues.checked.contains(&row.issue_id))
            .map(|row| row.identifier.clone())
            .collect(),
        _ => Vec::new(),
    }
}

/// EXP-1686: the `sessions.send` a to-agent start makes: the chipped issues
/// ride as `issueIds` and their refs lead the text BEFORE it seals
/// (`session-brief.json` `forwardTextCases`); an empty text stays omitted.
fn agent_forward_input(
    team_id: &str,
    agent_id: &str,
    subject: &Subject,
    text: &str,
    attachment_ids: Vec<String>,
) -> api::sessions::SendInput {
    let body = domain::session_kind::agent_forward_text(text, &forwarded_issue_identifiers(subject));
    let mut input = chat_launch::agent_send_input(team_id, agent_id, &body, attachment_ids);
    input.issue_ids = Some(forwarded_issue_ids(subject)).filter(|ids| !ids.is_empty());
    input
}

/// EXP-696: the machine the run starts on.
#[derive(Default)]
struct DevicePick {
    /// `None` before the first settle. EXP-1294: this machine or another,
    /// the start is the same `sessions.send` naming it.
    device_id: Option<String>,
    /// EXP-836: the machine a ▶ REQUESTED (`?device=`, `ChatSeed.device_id`).
    /// It outranks everything the moment it is a candidate — and keeps
    /// outranking the already-settled default until then. One-shot: a person's
    /// pick drops it, and it is never persisted as a default.
    requested: Option<String>,
    /// The machine the PERSON picked in the Device pin. STICKY: it survives its
    /// machine dropping out of the candidate list.
    picked: Option<String>,
    /// Whether the settled pick currently resolves to a candidate. `false` =
    /// its machine dropped out: the launch is blocked instead of re-pointing.
    resolved: bool,
    /// The pick's last known label — the blocker names an offline machine.
    label: Option<String>,
    /// The candidate list the picker last settled against.
    devices: Vec<queries::LaunchDevice>,
}

/// EXP-825: the field's hint follows the subject — byte-identical to the web
/// `composerPlaceholder` (components/launch-composer.tsx): a chat asks, a
/// picked subject takes optional extra instructions (NEW-2: prompts carry
/// no composer hint).
/// EXP-1019: both hints are the shared contract's, never local literals.
/// EXP-1253: with no subject the field asks the home's question.
const CHAT_PLACEHOLDER: &str = home_greeting::HOME_PLACEHOLDER;
const SUBJECT_PLACEHOLDER: &str = domain::contract::COMPOSER_UI_INSTRUCTIONS_PLACEHOLDER;

/// The hint for `subject`. The web `composerPlaceholder` rule, one for one.
fn placeholder_for_subject(subject: &Subject) -> SharedString {
    if matches!(subject, Subject::None) {
        return CHAT_PLACEHOLDER.into();
    }
    SUBJECT_PLACEHOLDER.into()
}

/// EXP-1037 — WHERE this composer is drawn. One view, one set of state, one
/// `send`/`start`; only the chrome around the launcher differs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Presentation {
    /// HOME (`Screen::Home`): the dawn over the centred column.
    Page,
    /// A dialog window opened by a play button ([`crate::composer_dialog`]):
    /// the launcher alone — headline, card, options, notes — and nothing of
    /// the page's chrome.
    Dialog,
}

pub(crate) struct ChatScreenView {
    nav: Entity<Navigation>,
    /// #EXP-1770: the readiness row under the composer (the shared
    /// readiness document, its row alone).
    readiness_row: Entity<crate::settings::readiness::ReadinessBlock>,
    presentation: Presentation,
    /// EXP-1037: the dialog's seed, applied on the first render that has a
    /// team AND synced shapes (the page takes the same seed off the nav).
    dialog_seed: Option<ChatSeed>,
    /// The team the page is scoped to; a switch resets every pick.
    team_id: Option<String>,
    input: Entity<TextareaState>,
    /// #FEED-219: the team's synced New chat draft (`newChat:<teamId>`,
    /// the page and the start dialog share it).
    draft: crate::composer_drafts::DraftField,
    /// The hint the field currently shows (see [`placeholder_for_subject`]).
    placeholder: SharedString,
    /// EXP-790: the completion overlay (`@` / `#` / `:`) over `input`; the
    /// composer card draws the chrome, so the widget draws none of its own.
    mention: Entity<MentionInput>,
    subject: Subject,
    /// S-3: the agent row's last tap (`None` = the default: the Assistant,
    /// else Temporary session; a page mount starts on it again).
    agent_pick: Option<String>,
    /// #FEED-316 (composer-menu.json `conditions.computerUsePick`): the
    /// Computer use pick of a message to the picked agent (untouched = the
    /// conversation's seed); a Cell so the render can settle it.
    agent_computer_use: std::cell::Cell<launch_options::AgentComputerUse>,
    /// #EXP-2027 (sidebar-tree.json): the composer's PRIMARY team when it is
    /// not the screen's: a team menu's New › Session, or a plain chat's
    /// Teams pick that left the screen's team out.
    team_override: Option<String>,
    /// #EXP-2249: the resolved default team, and what it was resolved for
    /// (the screen's team, the repo seed, how many teams, all synced).
    scope: Option<domain::scope_picker::ScopeDefault>,
    scope_key: Option<(Option<String>, usize, bool)>,
    /// #EXP-2273 (LIVE CUES): the default the chat opened with, the cues
    /// `scope` was last resolved for, how many moved it, whether the next
    /// team change keeps what is written.
    scope_opened: Option<domain::scope_picker::ScopeDefault>,
    scope_cues: Option<(domain::scope_picker::ScopeCues, bool)>,
    scope_flash: u32,
    scope_carry: bool,
    /// The repository picked by hand (a preselected one is no cue).
    repo_picked: Option<String>,
    /// #EXP-2772 (design-systems.json `composerPick`): the "+" › Design
    /// pick `(team, value)`; another team's pick reads untouched.
    design_picked: Option<(String, String)>,
    /// Stale-probe guard (old results must not land after a subject swap).
    probe_generation: u64,
    /// The team's saved prompts — live off the synced `prompts` shape;
    /// `actions_ready` = the shape reached readiness.
    actions: Vec<api::prompts::Prompt>,
    actions_ready: bool,
    /// Release review R5: the `#` picker's ranked list, memoised so a busy
    /// repaint never re-ranks the pool. EXP-1030: the picker's QUERY and its
    /// keyboard cursor are the primitive's now — this memo is all the host
    /// still holds.
    issue_pick_memo: RefCell<issue_picker::VisibleRowsMemo>,
    /// EXP-868: the issue picker's pool while nothing is picked, keyed by the
    /// team and the revisions of every collection it reads.
    team_pool: RefCell<Option<(TeamPoolKey, Rc<Vec<IssueRow>>)>>,
    /// EXP-946/EXP-1249: where the "+" tool actually painted, captured at
    /// prepaint (the `Popup` recipe). Its menu and the pickers it opens pick
    /// the side with room and cap themselves to it.
    plus_tool_bounds: Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
    /// EXP-1249: the picker a "+" menu row opened (anchored to the +), until
    /// it closes itself.
    open_picker: Option<ComposerPicker>,
    /// The team's connected repos (`repositories.list`, one fetch per team).
    team_repos: Vec<ActionRepoRow>,
    repos_team: Option<String>,
    /// EXP-822: the session's optional repository anchor (no-subject only).
    chat_repo: Option<ActionRepoRow>,
    /// #EXP-2171: a seeded repository pick (New chat in this repository),
    /// applied once the team's repositories are in.
    repo_seed: Option<String>,
    /// The ONE launch cluster's state (agent, model, effort, toggles, MCP,
    /// account). Built once the coding hub exists (the page can render
    /// before it does).
    launch: Option<LaunchOptionsSection>,
    device: DevicePick,
    /// EXP-792: the team's MCP servers with the person's own connection to
    /// each, one fetch per team; `None` while the fetch is out.
    /// #EXP-2079: each with its team's name while the pick reads SEVERAL
    /// teams (the Assistant's first-message pick).
    mcp: Option<Vec<(api::mcp_servers::McpServerListEntry, Option<String>)>>,
    mcp_team: Option<String>,
    /// #EXP-2079 (agent-settings.json `assistant.chatTeams`): the CHAT TEAMS
    /// key the composer's lists read (`@` members, `/` prompts, the `+` ›
    /// Issue pool, the MCP pick): the screen's team, or, while the agent row
    /// picks the viewer's Assistant, its chat teams (the Teams pick ∩ the
    /// synced teams, else all of them). Settled per render
    /// ([`Self::sync_list_team`]).
    list_team: Option<String>,
    images: PendingImages,
    /// The image strip's notice (too many / too big).
    notice: Option<SharedString>,
    /// Images are uploading (the send is in flight).
    sending: bool,
    /// EXP-1271: the send button's pending face and the card's STARTING row
    /// (`crate::feedback`), from Start until the send answers.
    start_pending: crate::feedback::Pending,
    starting: Option<Starting>,
    starting_generation: u64,
    /// Review #3: a start whose 30 s deadline passed before its send
    /// answered: the composer is idle again, and a late answer still lands
    /// ([`Self::start_landed`]).
    late: Option<LateStart>,
    /// Bumped whenever the draft is consumed ([`Self::after_started`]): an
    /// upload still running for that draft drops its result instead of
    /// starting the draft a second time.
    send_epoch: u64,
    /// EXP-1537: the composer as the last Send found it (text untrimmed +
    /// the strip's keys); a landed start takes out only that.
    sent: ComposerContent,
    focus_handle: FocusHandle,
    /// EXP-923: the page's one scroll. It holds the composer and NOTHING
    /// else.
    page_scroll: gpui::ScrollHandle,
    /// EXP-1155: the subject chips' band scrolls on its own once it passes
    /// its cap, so the rest of the launcher never has to.
    chips_scroll: gpui::ScrollHandle,
    /// EXP-1155: the dialog window follows its content (`None` on the page).
    dialog_fit: Option<DialogFit>,
    /// NEW-2: THE `/` menu over the draft — the team's prompts alone (no
    /// session yet, so no builtins); `None` = closed.
    slash: Option<(Vec<crate::slash_commands::SlashItem>, usize)>,
    slash_scroll: gpui::ScrollHandle,
    /// The draft the menu was dismissed (or picked) on; it stays shut until
    /// the draft changes.
    slash_dismissed_for: Option<String>,
    /// #EXP-2696 (new-composer.json): the tab picked (`None` = the default:
    /// the Assistant, else the first agent, else Issue).
    tab_pick: Option<String>,
    /// #EXP-2974: the picked tab's last known name, for when it is gone.
    tab_name: Option<String>,
    /// #EXP-2974: a launch that named no device takes the settled one as its
    /// tab once the device list is in.
    seeking_device: bool,
    /// #EXP-2696: THE team filter (All teams by default).
    team_filter: domain::new_composer::TeamFilter,
    /// #EXP-2696: the Issue tab's title (kept while another tab shows).
    title: Entity<TextareaState>,
    /// #EXP-2696: the Issue tab's status, priority, assignee and labels.
    issue_props: Option<Entity<crate::issue_draft::IssueDraft>>,
    /// A restored issue half waiting for its picks' entity.
    pending_issue_seed: Option<domain::composer_draft::DraftIssue>,
    /// #EXP-2696: the Issue tab's board (team > board).
    issue_board: Option<String>,
    /// #EXP-2696: each agent's model picked in the bottom row (agent id →
    /// model); it rides that agent's message (`sessions.send({agentId,
    /// model})`).
    agent_models: std::collections::HashMap<String, String>,
    /// #EXP-2696: the team each early upload landed in (attachment id →
    /// team): a send / Create in another team uploads it again.
    upload_teams: std::collections::HashMap<String, String>,
    /// #EXP-2696: an early upload is in flight.
    uploading_early: bool,
    /// #EXP-2696: the floating composer is expanded.
    expanded: bool,
    /// #EXP-2696: an issue create is in flight.
    creating: bool,
    /// #EXP-2696: the `new:` draft's state was restored (writes wait for it).
    restored: bool,
    /// #EXP-2696: a send / Create closed the composer: no "Draft saved".
    sent_away: bool,
    _subscriptions: Vec<Subscription>,
}

/// EXP-1155: the composer dialog sizes its WINDOW to the launcher instead of
/// opening at a fixed height and scrolling the rest away (the
/// `search_sheet::fit_to_content` precedent). The content's height is measured
/// at prepaint and IS the dialog's content box ([`dialog_fit_height`]).
struct DialogFit {
    /// The content-height cap (the opener viewport share the dialog opened
    /// against); past it the dialog's own scroll is the fallback.
    max_height: gpui::Pixels,
    /// The launcher's natural height, last frame.
    content_h: Rc<std::cell::Cell<gpui::Pixels>>,
}

/// The dialog's content-box height for a launcher `content` tall: `None` =
/// not measured yet, or already that tall (within a pixel). #EXP-2855: the
/// panel is chromeless and padless, so nothing is added. The fit used to add
/// "chrome" = the dialog's new height less the body's height of the frame
/// BEFORE; two content changes in a row (the draft's text, then the notes
/// row) left the first one's growth as an empty strip at the bottom.
fn dialog_fit_height(content: gpui::Pixels, max: gpui::Pixels, current: gpui::Pixels) -> Option<gpui::Pixels> {
    let target = content.min(max);
    (content > px(0.) && (target - current).abs() > px(1.)).then_some(target)
}

impl ChatScreenView {
    pub(crate) fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let nav = navigation::nav_for_window(window, cx);
        let input = cx.new(|cx| {
            crate::controls::web_textarea(2, 8, window, cx)
                .submit_on_enter(true)
                .placeholder(CHAT_PLACEHOLDER)
        });
        let mention = cx.new(|cx| {
            let mut mention = MentionInput::new(input.clone(), cx);
            mention.set_appearance(false);
            mention
        });
        // #EXP-2696: the Issue tab's title, one logical line (Enter moves on
        // to the text).
        let title = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(domain::new_composer::NEW_COMPOSER.copy.title_placeholder.clone())
                .auto_grow(1, 3)
                .submit_on_enter(true)
        });
        let mut subscriptions = vec![
            cx.subscribe_in(&title, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let field = this.input.read(cx).focus_handle(cx);
                    window.focus(&field, cx);
                }
                InputEvent::Change => {
                    this.save_state(cx);
                    cx.notify();
                }
                _ => {}
            }),
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                    // The blocker is a function of the draft, the `/`
                    // menu too.
                    InputEvent::Change => {
                        // #FEED-219: the person's edit, written synced
                        // (#EXP-2696: with the New composer's state).
                        let text = this.input.read(cx).value().to_string();
                        if this.restored {
                            let state = this.draft_state(cx);
                            this.draft.set_state(&text, state, cx);
                        }
                        this.draft.edited(&text, cx);
                        this.refresh_slash(cx);
                        cx.notify();
                    }
                    _ => {}
                },
            ),
            cx.observe(&nav, |_, _, cx| cx.notify()),
            // #FEED-219: the view going away writes what is pending.
            // #EXP-2696 (`composerDismiss`): a floating composer closed with
            // content keeps it as the draft and says so.
            cx.on_release(|this, cx| {
                this.draft.leave(cx);
                // Escape, close, a click outside: only a composer with
                // content (text, a title, a file) says "Draft saved"; an
                // empty one closes silently.
                let content = this.has_content(cx);
                let how = if this.sent_away { domain::new_composer::ComposerDismiss::Sent } else { domain::new_composer::ComposerDismiss::Close };
                if this.in_dialog() && domain::new_composer::composer_dismiss(how, content).toast {
                    cx.defer(crate::new_composer::draft_saved_toast);
                }
            }),
        ];
        let collections = Store::global(cx).collections();
        let synced_devices = collections.devices.clone();
        let synced_actions = collections.prompts.clone();
        let synced_sessions = collections.sessions.clone();
        let synced_worktrees = collections.device_worktrees.clone();
        let synced_agents = collections.agents.clone();
        let synced_drafts = collections.composer_drafts.clone();
        // #FEED-219: an untouched field follows the team's synced draft.
        subscriptions.push(cx.observe_in(&synced_drafts, window, |this: &mut Self, _, window, cx| {
            this.draft.reconcile(cx);
            if crate::composer_drafts::apply_follow(&this.draft, &this.input, window, cx) {
                this.refresh_slash(cx);
                cx.notify();
            }
        }));
        let steer_config = queries::steer_config(cx);
        subscriptions.push(cx.observe_in(&steer_config, window, |this: &mut Self, _, window, cx| {
            this.settle_device(window, cx);
            cx.notify();
        }));
        // EXP-696: the Device pick is a live read of the `devices` shape — a
        // machine going offline (or coming back) re-settles the pick.
        subscriptions.push(cx.observe_in(&synced_devices, window, |this: &mut Self, _, window, cx| {
            this.settle_device(window, cx);
            cx.notify();
        }));
        subscriptions.push(cx.observe(&synced_worktrees, |_: &mut Self, _, cx| cx.notify()));
        // NEW-3: the "+" menu's Message an agent › rows and the agent chip
        // read the synced `agents` rows.
        subscriptions.push(cx.observe(&synced_agents, |_: &mut Self, _, cx| cx.notify()));
        // NEW-2: the prompts list is a live read of the synced shape.
        subscriptions.push(cx.observe_in(&synced_actions, window, |this: &mut Self, _, window, cx| {
            this.refresh_actions(window, cx);
            cx.notify();
        }));
        // EXP-202: the one-session-per-issue blocker tracks both the local
        // registry and the synced rows — re-render whenever either moves.
        let local_sessions = coding_flow::LocalSessions::global(cx);
        subscriptions.push(cx.observe(&local_sessions, |_: &mut Self, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&synced_sessions, |_: &mut Self, _, cx| cx.notify()));
        // The doctor report lands after the window does — re-seed the agent
        // pick when it does, or the page would sit on "no agent" at first.
        if let Some(hub) = CodingHub::global_ref(cx) {
            subscriptions.push(cx.observe_in(&hub, window, |this: &mut Self, _, window, cx| {
                if let Some(launch) = this.launch.as_mut() {
                    launch.reconcile_agent(window, cx);
                }
                cx.notify();
            }));
        }
        let readiness_row = cx.new(|cx| crate::settings::readiness::ReadinessBlock::new("chat-readiness", window, cx));
        let mut this = Self {
            nav,
            readiness_row,
            presentation: Presentation::Page,
            dialog_seed: None,
            team_id: None,
            draft: Default::default(),
            input,
            placeholder: CHAT_PLACEHOLDER.into(),
            mention,
            subject: Subject::None,
            agent_pick: None,
            agent_computer_use: Default::default(),
            team_override: None,
            scope: None,
            scope_key: None,
            scope_opened: None,
            scope_cues: None,
            scope_flash: 0,
            scope_carry: false,
            repo_picked: None,
            design_picked: None,
            probe_generation: 0,
            actions: Vec::new(),
            actions_ready: false,
            issue_pick_memo: RefCell::new(issue_picker::VisibleRowsMemo::default()),
            team_pool: RefCell::new(None),
            plus_tool_bounds: Rc::new(std::cell::Cell::new(gpui::Bounds::default())),
            open_picker: None,
            team_repos: Vec::new(),
            repos_team: None,
            chat_repo: None,
            repo_seed: None,
            launch: None,
            device: DevicePick::default(),
            mcp: None,
            mcp_team: None,
            list_team: None,
            images: PendingImages::default(),
            notice: None,
            sending: false,
            start_pending: crate::feedback::Pending::default(),
            starting: None,
            starting_generation: 0,
            late: None,
            send_epoch: 0,
            sent: ComposerContent::default(),
            focus_handle: cx.focus_handle(),
            page_scroll: gpui::ScrollHandle::new(),
            chips_scroll: gpui::ScrollHandle::new(),
            dialog_fit: None,
            slash: None,
            slash_scroll: gpui::ScrollHandle::new(),
            slash_dismissed_for: None,
            tab_pick: None,
            tab_name: None,
            seeking_device: false,
            team_filter: domain::new_composer::TeamFilter::All,
            title,
            issue_props: None,
            pending_issue_seed: None,
            issue_board: None,
            agent_models: std::collections::HashMap::new(),
            upload_teams: std::collections::HashMap::new(),
            uploading_early: false,
            expanded: false,
            creating: false,
            restored: false,
            sent_away: false,
            _subscriptions: subscriptions,
        };
        this.ensure_launch(window, cx);
        this
    }

    /// EXP-1037 — the SAME composer, built for a dialog window and prefilled
    /// with `seed`. The seed is applied on the first render that has both a
    /// team and synced shapes, exactly like the page's pending seed.
    ///
    /// EXP-1155: `max_height` caps the content height the window grows to.
    pub(crate) fn dialog(
        seed: ChatSeed,
        max_height: gpui::Pixels,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> Self {
        let mut this = Self::new(window, cx);
        this.presentation = Presentation::Dialog;
        this.dialog_seed = Some(seed);
        this.dialog_fit = Some(DialogFit {
            max_height,
            content_h: Rc::new(std::cell::Cell::new(px(0.))),
        });
        // The dialog is opened to be typed into (or sent straight away): the
        // field takes focus the moment the window is up.
        let field = this.input.read(cx).focus_handle(cx);
        window.focus(&field, cx);
        this
    }

    /// Whether a start is in flight — the dialog's close gate.
    pub(crate) fn starting(&self) -> bool {
        self.sending || self.starting.is_some()
    }

    // ── starting (EXP-1271) ───────────────────────────────────────────────

    /// The device a start goes to, by its picker label (NEW-3: a message
    /// to an agent names the agent).
    fn start_device_label(&self, cx: &App) -> String {
        if self.to_agent(cx) {
            return self
                .selected_agent(cx)
                .and_then(|agent| agent.name)
                .unwrap_or_else(|| "the agent".to_string());
        }
        self.selected_device()
            .map(|device| device.label.clone())
            .unwrap_or_else(coding::default_device_label)
    }

    /// Start pressed: the send goes pending and the card shows the STARTING
    /// row, with the [`crate::feedback::STARTING_TIMEOUT`] deadline armed.
    /// Returns the start's generation.
    fn begin_starting(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> u64 {
        // A new start takes over: a late one, should it answer now, no
        // longer lands.
        if let Some(late) = self.late.take() {
            late.dismiss_toast(cx);
        }
        self.starting_generation += 1;
        let generation = self.starting_generation;
        let device = self.start_device_label(cx);
        self.starting = Some(Starting {
            device,
            since: std::time::Instant::now(),
            generation,
            sent: self.sent.clone(),
        });
        self.start_pending.start(cx);
        self.arm_deadline(generation, window, cx);
        cx.notify();
        generation
    }

    /// Start `generation`'s deadline counts from now.
    fn arm_deadline(&mut self, generation: u64, window: &mut Window, cx: &mut gpui::Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(crate::feedback::STARTING_TIMEOUT)
                .await;
            let _ = this.update_in(cx, |this, window, cx| this.time_out_start(generation, window, cx));
        })
        .detach();
    }

    /// Start `generation`'s send has not answered by its deadline: back to
    /// rest, and the timeout toast (`feedback-states.json`
    /// `starting.timeoutToast`) whose Retry sends the draft again. The send
    /// is not aborted: a late answer still lands ([`Self::start_landed`]).
    fn time_out_start(&mut self, generation: u64, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(starting) = self
            .starting
            .as_ref()
            .filter(|starting| starting.generation == generation)
        else {
            return;
        };
        let device = starting.device.clone();
        let sent = starting.sent.clone();
        self.end_starting(generation, cx);
        let (title, description) = crate::feedback::starting_timeout_copy(&device);
        let toast = crate::toast::Toast::error(title)
            .description(description)
            .action(crate::feedback::RETRY, self.retry_send(cx));
        let toast = crate::toast::show_dismissible(toast, window, cx);
        let draft = self.input.read(cx).value().to_string();
        if let Some(previous) = self.late.replace(LateStart {
            generation,
            draft,
            sent,
            toast: Some(toast),
        }) {
            previous.dismiss_toast(cx);
        }
    }

    /// A Retry: send the draft as it is NOW.
    fn retry_send(&self, cx: &gpui::Context<Self>) -> impl Fn(&mut Window, &mut App) + 'static {
        let weak = cx.entity().downgrade();
        move |window, cx| {
            let _ = weak.update(cx, |this, cx| this.send(window, cx));
        }
    }

    /// Start `generation`'s send answered with `session_id`. Returns whether
    /// the composer lands on it.
    ///
    /// - In time: the start settles, the draft clears, the root opens.
    /// - LATE, draft unchanged since its send and no other start in flight:
    ///   the error clears, the draft clears, the root opens, as if in time.
    /// - LATE otherwise: the error clears and nothing else happens (the
    ///   session shows in Running).
    fn start_landed(&mut self, generation: u64, window: &mut Window, cx: &mut gpui::Context<Self>) -> bool {
        let in_time = self
            .starting
            .as_ref()
            .is_some_and(|starting| starting.generation == generation);
        let late = self.late.take_if(|late| late.generation == generation);
        let sent = self
            .starting
            .as_ref()
            .filter(|starting| starting.generation == generation)
            .map(|starting| starting.sent.clone());
        let (open, sent) = if in_time {
            self.end_starting(generation, cx);
            (true, sent.unwrap_or_default())
        } else if let Some(late) = late {
            late.dismiss_toast(cx);
            let open = self.starting.is_none() && self.input.read(cx).value().as_ref() == late.draft;
            (open, late.sent)
        } else {
            (false, ComposerContent::default())
        };
        if open {
            self.after_started(&sent, window, cx);
        }
        cx.notify();
        open
    }

    /// FEED-79: a start that failed (refused, unreachable, nothing to run
    /// on) is the error toast; Retry sends the kept draft again.
    fn start_failed(&mut self, message: SharedString, cx: &mut gpui::Context<Self>) {
        crate::action_error::failed_action_with_retry(
            "start",
            "the session",
            Some(message.to_string()),
            self.retry_send(cx),
            cx,
        );
        cx.notify();
    }

    /// The start `generation` settled (landed, failed or timed out): the
    /// send and the card return to rest. A later start's state survives.
    fn end_starting(&mut self, generation: u64, cx: &mut gpui::Context<Self>) {
        if self
            .starting
            .take_if(|starting| starting.generation == generation)
            .is_none()
        {
            return;
        }
        self.start_pending.finish();
        cx.notify();
    }

    fn in_dialog(&self) -> bool {
        matches!(self.presentation, Presentation::Dialog)
    }

    /// #EXP-2841: the expanded floating composer gives its height to the
    /// text (new-composer.json `presentation`).
    fn fills_dialog(&self) -> bool {
        self.expanded && self.in_dialog()
    }

    // ── team scope ────────────────────────────────────────────────────────

    /// Point every per-team read at the active team; a switch resets the
    /// subject and the picks (screens are team-scoped).
    fn sync_team(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        // #EXP-2249 (scope-picker.json): the viewer's pick, else the resolved
        // default; with none the lists still read a team, the send waits
        // ([`Self::scope_open`]).
        self.settle_scope(cx);
        let carry = std::mem::take(&mut self.scope_carry);
        let team_id = self
            .team_override
            .clone()
            .or_else(|| self.scope.as_ref().and_then(|scope| scope.team_id.clone()))
            .or_else(|| navigation::screen_team_id(&self.nav, cx));
        if team_id == self.team_id {
            return;
        }
        // #EXP-2249: a pick (#EXP-2273: a cue) moves the destination alone: the
        // text with its caret, the agent row and the device stay (a team's own
        // draft never replaces what is being typed).
        let written = self.input.read(cx).value().to_string();
        let before = self.draft.clone();
        let device = self.device.device_id.clone();
        let agent_pick = self.agent_pick.clone();
        self.team_id = team_id.clone();
        // #FEED-219: the New composer's draft. #EXP-2696: ONE per person
        // (`new:<userId>`), its team the team it scopes now.
        let target = team_id.as_ref().and(crate::new_composer::draft_target(cx));
        if self.draft.retarget(target, team_id.clone(), cx) {
            if carry && !written.trim().is_empty() {
                if let (Some(key), Some(team)) = (before.key(), before.team_id()) {
                    crate::composer_drafts::write_now(key, team, "", cx);
                }
                self.draft.edited(&written, cx);
            } else {
                crate::composer_drafts::apply_follow(&self.draft, &self.input, window, cx);
            }
        }
        self.subject = Subject::None;
        // EXP-1551 (DEV-ONLY, `EXP_DEV_COMPOSER_MENU=temporary`): the page
        // photographs its "+" menu for a Temporary session.
        self.agent_pick = (matches!(self.presentation, Presentation::Page)
            && crate::screens::dev_composer_menu_temporary())
        .then(|| "temporary".to_string());
        // S-3: the viewer's Assistant is created on first use (once per team
        // per app run).
        if let Some(team_id) = team_id.as_deref() {
            crate::session_data::ensure_assistant(team_id, cx);
        }
        self.probe_generation += 1;
        // #EXP-2079: the lists read the chat teams ([`Self::lists_team`]).
        let lists = self.lists_team(cx);
        self.list_team = lists.clone();
        self.mention.update(cx, |mention, _| {
            mention.set_source(lists.map(crate::markdown::store_completion_source));
        });
        self.refresh_actions(window, cx);
        // #EXP-1752: the candidates are team-scoped (#EXP-1440): a team
        // landing after the launch cluster re-settles them.
        self.settle_device(window, cx);
        self.ensure_repos_loaded(cx);
        self.ensure_mcp_loaded(cx);
        if let Some(launch) = self.launch.as_mut() {
            // The new team's `enabled_by_default` servers seed afresh once
            // its list lands; the old team's ticks mean nothing here.
            launch.reset_mcp_seed();
        }
        if carry {
            self.agent_pick = agent_pick;
            if let Some(device) = device.filter(|device| self.device.devices.iter().any(|row| row.device_id == *device)) {
                self.device.requested = Some(device);
                self.settle_device(window, cx);
            }
        }
    }

    /// The launch cluster, built once the coding hub exists.
    fn ensure_launch(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.launch.is_some() || CodingHub::global_ref(cx).is_none() {
            return;
        }
        let mut launch = LaunchOptionsSection::new(window, cx);
        launch.reconcile_agent(window, cx);
        self.launch = Some(launch);
        // EXP-696: settle the machine, which may re-seed the cluster off a
        // remote advertisement.
        self.settle_device(window, cx);
    }

    fn launch_ref(&self) -> &LaunchOptionsSection {
        self.launch.as_ref().expect("the launch cluster is built before it is read")
    }

    fn launch_access(this: &mut Self) -> &mut LaunchOptionsSection {
        this.launch.as_mut().expect("the launch cluster is built before it is edited")
    }

    // ── the seed (every play button) ──────────────────────────────────────

    /// Apply a [`ChatSeed`]: its issues become the subject, a device seed
    /// is a sticky explicit pick, text lands on an EMPTY draft.
    fn apply_seed(&mut self, seed: ChatSeed, window: &mut Window, cx: &mut gpui::Context<Self>) {
        // #EXP-2027: New › Session = this team as the primary team and pick.
        if let Some(repo) = seed.repository_id.clone() {
            self.repo_seed = Some(repo);
            self.apply_repo_seed();
        }
        if let Some(team) = seed.team_id.clone() {
            self.team_override = Some(team);
            self.sync_team(window, cx);
            // A session, not a message to the Assistant: the agent row's
            // Temporary session.
            self.agent_pick = Some("temporary".to_string());
        }
        // #EXP-2696: a New issue opener's board and status.
        if let Some(board) = seed.board_id.clone() {
            self.issue_board = Some(board);
        }
        if let Some(status) = seed.status_id.clone() {
            self.pending_issue_seed = Some(domain::composer_draft::DraftIssue { status: Some(status), ..Default::default() });
        }
        let seeded_tab = seed.tab.clone();
        let seeded_device = seed.device_id.clone();
        let launches = !seed.issue_ids.is_empty() || seed.device_id.is_some() || seed.team_id.is_some();
        // S-3 (`agentRow.seedCases`): a seeded launch starts the agent row on
        // Temporary session, so the send is a launch with the subject, never
        // a message to the Assistant.
        if let Some(pick) =
            domain::composer_agent_row::seed_pick(!seed.issue_ids.is_empty(), false, seed.device_id.is_some())
        {
            self.agent_pick = Some(pick);
        }
        // #EXP-2249: a play subject's own team is the context.
        let subject_team = seed.issue_ids.iter().find_map(|id| {
            let collections = Store::try_global(cx)?.collections();
            let board = collections.issues.read(cx).get(id)?.board_id.clone();
            collections.boards.read(cx).get(&board).map(|board| board.team_id.clone())
        });
        if let Some(team) = subject_team.filter(|_| seed.team_id.is_none()) {
            let pick = self.agent_pick.clone();
            self.team_override = Some(team);
            self.sync_team(window, cx);
            self.agent_pick = pick;
        }
        if !seed.issue_ids.is_empty() {
            self.set_issue_subject(seed.issue_ids.into_iter().collect(), cx);
        }
        if let Some(device_id) = seed.device_id {
            // EXP-836: a REQUEST, not a settle input — this screen is
            // long-lived, so the default machine has already settled by now and
            // the request has to outrank it.
            self.device.requested = Some(device_id);
            self.settle_device(window, cx);
        }
        if let Some(text) = seed.text {
            if self.input.read(cx).value().trim().is_empty() {
                self.mention
                    .update(cx, |mention, cx| mention.insert_text(&text, window, cx));
            }
        }
        // #EXP-2696: the opener seeds the tab (New issue = Issue, a launch =
        // its device).
        self.seed_tab(seeded_tab, seeded_device, launches);
        self.settle_tab(window, cx);
        if self.tab_pick.as_deref() == Some(domain::new_composer::ISSUE_TAB) {
            let title = self.title.read(cx).focus_handle(cx);
            window.focus(&title, cx);
        }
        cx.notify();
    }

    // ── subject: issues ───────────────────────────────────────────────────

    /// Replace the subject with these checked issues (a seed, or the first
    /// pick while an action was the subject) and probe them.
    fn set_issue_subject(&mut self, checked: HashSet<String>, cx: &mut gpui::Context<Self>) {
        let Some(team_id) = self.lists_team(cx) else {
            return;
        };
        let rows = issue_picker::snapshot_rows(cx, &team_id, &checked);
        let checked: HashSet<String> = rows
            .iter()
            .filter(|row| checked.contains(&row.issue_id))
            .map(|row| row.issue_id.clone())
            .collect();
        self.probe_generation += 1;
        self.subject = Subject::Issues(IssueSubject {
            rows: Rc::new(rows),
            checked: checked.clone(),
            repos: HashMap::new(),
        });
        for issue_id in checked {
            self.ensure_probe(issue_id, cx);
        }
        self.agent_pick = agent_pick_after_subject(&self.subject, self.agent_pick.as_deref());
    }

    /// The issues the `#` picker currently has checked — the primitive's
    /// `value`, and what a reported SET is diffed against to name the one row
    /// that moved.
    fn checked_issue_ids(&self) -> HashSet<String> {
        match &self.subject {
            Subject::Issues(issues) => issues.checked.clone(),
            _ => HashSet::new(),
        }
    }

    /// The `#` picker's toggle: check/uncheck an issue, swapping an action
    /// subject out for issues on the first check, and back to no subject on
    /// the last uncheck.
    fn toggle_issue(&mut self, issue_id: String, on: bool, _window: &mut Window, cx: &mut gpui::Context<Self>) {
        match &mut self.subject {
            Subject::Issues(issues) => {
                if on {
                    issues.checked.insert(issue_id.clone());
                    self.ensure_probe(issue_id, cx);
                    self.agent_pick = agent_pick_after_subject(&self.subject, self.agent_pick.as_deref());
                } else {
                    issues.checked.remove(&issue_id);
                    if issues.checked.is_empty() {
                        self.clear_subject(cx);
                    }
                }
            }
            _ if on => self.set_issue_subject([issue_id].into_iter().collect(), cx),
            _ => {}
        }
        cx.notify();
    }

    /// Back to no subject: no chips, plan mode off.
    fn clear_subject(&mut self, cx: &mut gpui::Context<Self>) {
        self.subject = Subject::None;
        self.probe_generation += 1;
        cx.notify();
    }

    /// Kick ONE `repositories.forIssue` probe for `issue_id` if it never ran
    /// (background executor, generation-guarded). Lazy by design: only
    /// checked issues probe.
    fn ensure_probe(&mut self, issue_id: String, cx: &mut gpui::Context<Self>) {
        let Subject::Issues(issues) = &mut self.subject else {
            return;
        };
        if issues.repos.contains_key(&issue_id) {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            issues
                .repos
                .insert(issue_id, RepoState::Error("Not signed in.".to_string()));
            return;
        };
        issues.repos.insert(issue_id.clone(), RepoState::Loading);
        let generation = self.probe_generation;
        let probe_id = issue_id.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api::repositories::for_issue(&trpc, &probe_id) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.probe_generation != generation {
                    return; // superseded
                }
                let Subject::Issues(issues) = &mut this.subject else {
                    return;
                };
                let state = match result {
                    Ok(repo) => RepoState::Ready(repo),
                    Err(err) => RepoState::Error(err.to_string()),
                };
                // #N-15: an unresolvable issue STAYS checked — it is still
                // the subject the headline names — and the repository gate
                // (`chat_launch::repo_blocker`) says why it cannot start.
                // Unchecking it silently left the chip up and the send
                // blocked on "Select at least one issue.".
                issues.repos.insert(issue_id, state);
                cx.notify();
            });
        })
        .detach();
    }

    // ── subject: action ───────────────────────────────────────────────────

    /// Refresh the team's prompts from the synced `prompts` shape.
    fn refresh_actions(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(team_id) = self.lists_team(cx) else {
            self.actions = Vec::new();
            self.actions_ready = false;
            return;
        };
        let (actions, ready) = queries::team_prompts(cx, &team_id);
        self.actions = actions;
        self.actions_ready = ready;
    }

    /// Pick an action: the subject becomes that ONE chip (issues, if any,
    /// are dropped — the swap rule), its picks reset.
    fn select_action(&mut self, action_id: String, cx: &mut gpui::Context<Self>) {
        self.probe_generation += 1;
        self.subject = Subject::Action(ActionSubject { action_id });
        // S-3: a prompt starts a new root: the agent row moves to Temporary
        // session (a message to an agent takes no prompt).
        self.agent_pick = agent_pick_after_subject(&self.subject, self.agent_pick.as_deref());
        cx.notify();
    }

    /// The picked prompt's row, if the list holds it.
    fn selected_action(&self) -> Option<&api::prompts::Prompt> {
        let Subject::Action(subject) = &self.subject else {
            return None;
        };
        self.actions
            .iter()
            .find(|action| action.id == subject.action_id)
    }

    // ── the `/` menu (NEW-2) ──────────────────────────────────────────────

    /// Re-derive the `/` menu from the draft (web `launch-composer`: the
    /// team's prompts, no builtins — there is no session yet).
    fn refresh_slash(&mut self, cx: &mut gpui::Context<Self>) {
        let draft = self.input.read(cx).value().to_string();
        if self.slash_dismissed_for.as_deref() == Some(draft.as_str()) {
            self.slash = None;
            return;
        }
        self.slash_dismissed_for = None;
        let prompts: Vec<crate::slash_commands::SlashPrompt> = self
            .actions
            .iter()
            .map(crate::slash_commands::SlashPrompt::from)
            .collect();
        let items = crate::slash_commands::slash_items(&draft, None, &prompts);
        self.slash = if items.is_empty() {
            None
        } else {
            let selected = self
                .slash
                .as_ref()
                .map_or(0, |(_, selected)| *selected)
                .min(items.len() - 1);
            Some((items, selected))
        };
    }

    fn move_slash(&mut self, delta: isize, cx: &mut gpui::Context<Self>) {
        if let Some((items, selected)) = self.slash.as_mut() {
            let len = items.len() as isize;
            if len > 0 {
                *selected = (*selected as isize + delta).rem_euclid(len) as usize;
                self.slash_scroll.scroll_to_item(*selected);
                cx.notify();
            }
        }
    }

    /// A pick makes the prompt the SUBJECT (its chip) and clears the `/name`
    /// it was typed as; the send then carries `promptId`.
    fn accept_slash(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some((items, selected)) = self.slash.take() else {
            return;
        };
        if let Some(crate::slash_commands::SlashItem::Prompt(prompt)) = items.get(selected).cloned() {
            self.slash_dismissed_for = Some(String::new());
            self.select_action(prompt.id, cx);
            self.input
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.draft.edited("", cx);
        }
        cx.notify();
    }

    /// #EXP-1434: the "+" menu's Prompts › pick = what the `/` pick does
    /// here: the prompt becomes the new session's SUBJECT.
    fn pick_menu_prompt(
        &mut self,
        prompt: crate::slash_commands::SlashPrompt,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.slash = None;
        self.select_action(prompt.id, cx);
        self.input.read(cx).focus_handle(cx).focus(window, cx);
    }

    fn on_slash_up(&mut self, _: &input::MoveUp, _: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.slash.is_some() {
            self.move_slash(-1, cx);
            cx.stop_propagation();
        }
    }

    fn on_slash_down(&mut self, _: &input::MoveDown, _: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.slash.is_some() {
            self.move_slash(1, cx);
            cx.stop_propagation();
        }
    }

    fn on_slash_escape(&mut self, _: &input::Escape, _: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.slash.take().is_some() {
            self.slash_dismissed_for = Some(self.input.read(cx).value().to_string());
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// With the menu open Enter ACCEPTS, and the field never emits the
    /// `PressEnter` that starts.
    fn on_slash_enter(&mut self, action: &input::Enter, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.slash.is_some() && !action.shift {
            self.accept_slash(window, cx);
            cx.stop_propagation();
        }
    }

    fn on_slash_tab(&mut self, _: &input::IndentInline, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.slash.is_some() {
            self.accept_slash(window, cx);
            cx.stop_propagation();
        }
    }

    /// THE `/` menu over the card (the session
    /// composer's [`crate::composer::session_slash_menu`]).
    fn render_slash(&self, window: &Window, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let (items, selected) = self.slash.as_ref()?;
        Some(crate::composer::session_slash_menu(
            "chat-slash-menu",
            "chat-slash-row",
            items,
            *selected,
            &self.slash_scroll,
            |this: &mut Self, index, cx| {
                if let Some((_, selected)) = this.slash.as_mut() {
                    if *selected != index {
                        *selected = index;
                        cx.notify();
                    }
                }
            },
            |this: &mut Self, index, window, cx| {
                if let Some((_, selected)) = this.slash.as_mut() {
                    *selected = index;
                }
                this.accept_slash(window, cx);
            },
            window,
            cx,
        ))
    }

    // ── subject: agent (NEW-3) ────────────────────────────────────────────

    /// The agent the send goes to (`None` = Temporary session): #EXP-2974 the
    /// selected tab's own, whatever team it is in, never a fallback.
    fn selected_agent(&self, cx: &App) -> Option<domain::rows::AgentDefRow> {
        self.tab_agent(cx)
    }

    /// Whether the send goes to an agent (no device, no runner rows).
    fn to_agent(&self, cx: &App) -> bool {
        self.selected_agent(cx).is_some()
    }

    /// #FEED-316 (composer-menu.json `conditions.computerUse`): the picked
    /// agent's Computer use toggle (`on`, the conversation's `seed`) while
    /// the agent's own device offers it; `None` = no row, no key.
    fn agent_computer_use(&self, cx: &App) -> Option<(bool, bool)> {
        let agent = self.selected_agent(cx)?;
        let conversation = crate::session_data::my_conversation(&agent.id, cx);
        let state = launch_options::agent_computer_use_seed(&agent.id, conversation.as_ref(), cx);
        if !state.offered {
            return None;
        }
        let mut pick = self.agent_computer_use.get();
        let on = pick.settle(launch_options::recipient_key(&agent.id), state.seed);
        self.agent_computer_use.set(pick);
        Some((on, state.seed))
    }

    /// #FEED-316: the "+" menu's Computer use toggle of a message to the
    /// picked agent flipped to `on`.
    fn set_agent_computer_use(&mut self, on: bool, cx: &App) {
        let Some(agent) = self.selected_agent(cx) else {
            return;
        };
        let mut pick = self.agent_computer_use.get();
        pick.pick(launch_options::recipient_key(&agent.id), on);
        self.agent_computer_use.set(pick);
    }

    /// #EXP-2079 (agent-settings.json `assistant.chatTeams`): the chat teams
    /// key the composer's lists read right now: the screen's team for a new
    /// chat or a team agent, the Assistant's chat teams (its own personal
    /// team is never synced: every synced team, #EXP-2782 no Teams pick)
    /// while the row picks the viewer's Assistant.
    fn lists_team(&self, cx: &App) -> Option<String> {
        match self.selected_agent(cx).filter(|agent| crate::teams_pick::is_my_assistant(agent, cx)) {
            Some(assistant) => crate::chat_teams::key(assistant.team_id.as_deref(), None, cx)
                .or_else(|| self.team_id.clone()),
            None => self.team_id.clone(),
        }
    }

    /// Re-point the lists when [`Self::lists_team`] moved (the agent row's
    /// pick, the Teams pick, a team that synced).
    fn sync_list_team(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let next = self.lists_team(cx);
        if next == self.list_team {
            return;
        }
        self.list_team = next.clone();
        self.mention.update(cx, |mention, _| {
            mention.set_source(next.map(crate::markdown::store_completion_source));
        });
        self.refresh_actions(window, cx);
    }

    /// #EXP-1715: the row picks the viewer's own Assistant (the Teams pick).
    fn to_assistant(&self, cx: &App) -> bool {
        self.selected_agent(cx).is_some_and(|agent| crate::teams_pick::is_my_assistant(&agent, cx))
    }

    /// #EXP-2249: the screen's own team (`context`): the team menu's New ›
    /// Session, the team of what the window shows, the subject's.
    fn scope_context(&self, cx: &App) -> crate::scope_pill::Open {
        let screen = navigation::shown_team_id(&self.nav, cx);
        crate::scope_pill::Open::team(screen.or_else(navigation::dev_team))
    }

    /// #EXP-2273: what the composer says about its team right now.
    fn scope_cues(&self, cx: &App) -> domain::scope_picker::ScopeCues {
        let mut cues = crate::scope_pill::text_cues(&self.input.read(cx).value());
        let device = self.device.picked.as_deref().and_then(|id| self.device.devices.iter().find(|row| row.device_id == id));
        cues.repository_id = crate::scope_pill::repository_cue(self.repo_picked.as_deref(), device.map(|row| row.row_id.as_str()), cx);
        cues
    }

    /// #EXP-2249: the new chat's default team, resolved once per context (a
    /// pick by hand outranks it). Again while the rows it reads still sync.
    fn settle_scope(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(store) = Store::try_global(cx) else { return };
        let collections = store.collections();
        let settled = collections.issues.read(cx).is_ready() && collections.sessions.read(cx).is_ready();
        let context = navigation::shown_team_id(&self.nav, cx);
        let teams = collections.teams.read(cx).iter().count();
        let key = (context, teams, settled);
        if self.scope_opened.is_none() || self.scope_key.as_ref() != Some(&key) {
            // Rows that sync later re-open the same default quietly.
            let moved = self.scope_key.as_ref().map(|key| &key.0) != Some(&key.0);
            self.scope_key = Some(key);
            let open = self.scope_context(cx);
            let opened = crate::scope_pill::resolve(crate::scope_pill::Surface::Chat, &open, cx);
            if moved || self.scope.is_none() {
                self.scope = Some(opened.clone());
            }
            self.scope_opened = Some(opened);
            self.scope_cues = None;
        }
        self.follow_scope(cx);
    }

    /// #EXP-2273 (`scopeFollow`): the cues are read again on every change,
    /// until the viewer picks by hand.
    fn follow_scope(&mut self, cx: &mut gpui::Context<Self>) {
        let (Some(opened), Some(held)) = (self.scope_opened.clone(), self.scope.clone()) else { return };
        let picked = self.team_override.is_some()
            || !matches!(self.subject, Subject::None)
            || self.sending
            || self.starting.is_some()
            || self.to_agent(cx);
        let cues = self.scope_cues(cx);
        if self.scope_cues.as_ref() == Some(&(cues.clone(), picked)) {
            return;
        }
        let fresh = match cues == Default::default() {
            true => opened.clone(),
            false => {
                let open = crate::scope_pill::Open { cues: cues.clone(), ..self.scope_context(cx) };
                crate::scope_pill::resolve(crate::scope_pill::Surface::Chat, &open, cx)
            }
        };
        let (next, flash) = domain::scope_picker::scope_follow(&opened, &held, &fresh, picked);
        self.scope_cues = Some((cues, picked));
        self.scope_carry = next.team_id != held.team_id;
        self.scope = Some(next);
        if flash {
            self.scope_flash += 1;
        }
    }

    /// #EXP-2249: nothing named the team and the viewer has not either: a
    /// plain chat waits for a pick.
    fn scope_open(&self) -> bool {
        self.team_override.is_none() && self.scope.as_ref().is_some_and(|scope| scope.team_id.is_none())
    }

    /// #EXP-2249: the pill's pick of a plain chat's team. The text moves
    /// along (a team's own draft never replaces what is being typed).
    fn pick_scope(&mut self, team: String, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.team_override = Some(team);
        // The pill is a plain chat's: the agent row stays on it.
        self.agent_pick = Some("temporary".to_string());
        self.follow_scope(cx);
        self.scope_carry = true;
        self.sync_team(window, cx);
        cx.notify();
    }

    /// #EXP-2249 (composer-menu.json `scopePill`): the pill right of the +.
    /// A plain chat's one team; an agent's chat (the Assistant's included,
    /// #EXP-2782: it has no team scope) has none, nor has a viewer with one
    /// team.
    fn scope_pill(&self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let view = cx.entity().downgrade();
        if self.to_agent(cx) || !crate::teams_pick::several_teams(cx) {
            return None;
        }
        let pill = crate::scope_pill::ScopePill {
            id: "chat".into(),
            surface: crate::scope_pill::Surface::Chat,
            value: domain::scope_picker::ScopeValue {
                team_id: self.team_id.clone().filter(|_| !self.scope_open()),
                ..Default::default()
            },
            resolved: self.scope.clone().filter(|_| self.team_override.is_none()),
            only: None,
            disabled: self.sending,
            flash: self.scope_flash,
            host: Some(self.focus_handle.clone()),
            subtle: true,
            on_pick: Rc::new(move |team, window, cx| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |this, cx| this.pick_scope(team, window, cx));
                }
            }),
        };
        Some(pill.render(cx))
    }

    /// A tap on the agent row (tapping the selected circle keeps it).
    pub(crate) fn pick_agent(&mut self, pick: String, cx: &mut gpui::Context<Self>) {
        if apply_row_pick(&mut self.subject, &mut self.agent_pick, pick) {
            // A dropped prompt: stale probes must not land (`clear_subject`).
            self.probe_generation += 1;
        }
        cx.notify();
    }

    // ── fetches: repos, MCP ───────────────────────────────────────────────

    /// EXP-822: the team's repositories for the Repository pick and the
    /// action repo inputs. One fetch per team; best-effort.
    fn ensure_repos_loaded(&mut self, cx: &mut gpui::Context<Self>) {
        if self.team_id == self.repos_team {
            return;
        }
        self.team_repos = Vec::new();
        self.chat_repo = None;
        self.repo_picked = None;
        // NEW-39: the marker lands only once the fetch can run, so a team
        // that syncs before the auth context retries on the next render.
        let (Some(team), Some(trpc)) = (self.team_id.clone(), queries::trpc_client(cx)) else {
            self.repos_team = None;
            return;
        };
        self.repos_team = Some(team.clone());
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let rows = action_run::fetch_repositories(&trpc, &team)
                        .inspect_err(|err| log::debug!("[ui] repositories.list for chat: {err}"))
                        .ok()?;
                    Some((team, rows))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some((team, rows)) = loaded else {
                    return;
                };
                // A team switch under the fetch wins.
                if this.repos_team.as_deref() != Some(team.as_str()) {
                    return;
                }
                this.chat_repo = action_run::preselect_repo(&rows);
                this.team_repos = rows;
                this.apply_repo_seed();
                cx.notify();
            });
        })
        .detach();
    }

    /// #EXP-2171 (coding-readiness.json `chatRepo`): a seeded pick wins
    /// once it is one of the loaded team's repositories (the seed's team
    /// loads after a team switch); consumed then.
    fn apply_repo_seed(&mut self) {
        let Some(seed) = self.repo_seed.clone() else { return };
        let input = domain::coding_readiness::ChatRepoInput {
            pick: Some(seed.clone()),
            issue: None,
            team_repository_ids: self.team_repos.iter().map(|repo| repo.id.clone()).collect(),
        };
        if domain::coding_readiness::chat_repository(&input).as_deref() != Some(seed.as_str()) {
            return;
        }
        self.chat_repo = self.team_repos.iter().find(|repo| repo.id == seed).cloned();
        self.repo_seed = None;
    }

    /// EXP-792: one `mcpServers.list` per team (it carries the person's own
    /// connection to each server).
    fn ensure_mcp_loaded(&mut self, cx: &mut gpui::Context<Self>) {
        // #EXP-2079 (`assistant.chatTeams` (3)): the servers of the chat
        // teams, team by team; with more than one each row names its team.
        let list_team = self.lists_team(cx);
        if list_team == self.mcp_team {
            return;
        }
        self.mcp = None;
        // NEW-39: the marker lands only once the fetch can run, so a team
        // that syncs before the auth context retries on the next render
        // (the "+" menu's MCP servers row).
        let (Some(team), Some(trpc)) = (list_team, queries::trpc_client(cx)) else {
            self.mcp_team = None;
            return;
        };
        self.mcp_team = Some(team.clone());
        let teams: Vec<(String, Option<String>)> = {
            let ids = crate::chat_teams::teams_of(&team);
            let named = ids.len() > 1;
            let rows = Store::global(cx).collections().teams.read(cx);
            ids.into_iter()
                .map(|id| {
                    let name = named.then(|| rows.get(&id).map(|row| row.name.clone())).flatten();
                    (id, name)
                })
                .collect()
        };
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let mut loaded = Vec::new();
                    for (team_id, team_name) in teams {
                        let listed = api::mcp_servers::list(&trpc, &team_id)
                            .inspect_err(|err| log::debug!("[ui] mcpServers.list for chat: {err}"))
                            .ok()?;
                        loaded.extend(listed.into_iter().map(|entry| (entry, team_name.clone())));
                    }
                    Some((team, loaded))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some((team, loaded)) = loaded else {
                    return;
                };
                if this.mcp_team.as_deref() != Some(team.as_str()) {
                    return;
                }
                this.mcp = Some(loaded);
                cx.notify();
            });
        })
        .detach();
    }

    /// EXP-792: the team's servers as the pick offers them, greyed where the
    /// person has not connected (the server holds the credential, so the
    /// target machine does not matter).
    fn mcp_options(&self) -> Vec<launch_options::McpServerOption> {
        let Some(entries) = self.mcp.as_ref() else {
            return Vec::new();
        };
        entries
            .iter()
            .map(|(entry, team_name)| launch_options::McpServerOption {
                team_name: team_name.clone(),
                id: entry.config.id.clone(),
                name: entry.config.name.clone(),
                blocked: launch_options::mcp_block_reason(&entry.connection),
                enabled_by_default: entry.config.enabled_by_default,
                url: entry.config.url.clone(),
                command: entry.config.command.clone(),
            })
            .collect()
    }

    // ── device (EXP-696) ──────────────────────────────────────────────────

    /// Recompute the candidate machines and settle the pick
    /// ([`queries::settled_device`]). A pick that newly RESOLVES re-points
    /// the options cluster at that machine; one whose machine dropped out
    /// keeps everything as it was.
    fn settle_device(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.launch.is_none() {
            return;
        }
        // #EXP-2746: the launch composer also offers an online phone.
        self.device.devices = if let Some(team_id) = self.team_id.clone() {
            queries::launch_devices_with_phones(Some(&team_id), cx)
        } else {
            Vec::new()
        };
        let next = queries::settled_device(
            &self.device.devices,
            self.device.requested.as_deref(),
            self.device.picked.as_deref(),
        );
        let label = next.as_deref().and_then(|id| {
            self.device
                .devices
                .iter()
                .find(|device| device.device_id == id)
                .map(|device| device.label.clone())
        });
        let resolved = label.is_some();
        if let Some(label) = label {
            self.device.label = Some(label);
        }
        let changed = next != self.device.device_id;
        self.device.device_id = next;
        let reseed = resolved && (changed || !self.device.resolved);
        self.device.resolved = resolved;
        if reseed {
            self.apply_device_defaults(window, cx);
        } else if let Some(runner) = self.remote_device().and_then(|device| device.local.clone()) {
            // #EXP-2746: the phone's models report moved under the pick.
            if let Some(launch) = self.launch.as_mut() {
                launch.refresh_local(runner);
            }
        }
    }

    /// The PERSON's pick from the Device pin. It drops any pending ▶ request
    /// (EXP-836: a request is one-shot and never fights a human choice).
    fn set_device(&mut self, device_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.device.picked = Some(device_id.clone());
        self.device.requested = None;
        if self.device.device_id.as_deref() == Some(device_id.as_str()) && self.device.resolved {
            return;
        }
        let label = self
            .device
            .devices
            .iter()
            .find(|device| device.device_id == device_id)
            .map(|device| device.label.clone());
        self.device.resolved = label.is_some();
        if let Some(label) = label {
            self.device.label = Some(label);
        }
        self.device.device_id = Some(device_id);
        if self.device.resolved {
            self.apply_device_defaults(window, cx);
        }
    }

    /// Re-point the options cluster at the settled machine.
    fn apply_device_defaults(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let remote = self.remote_device().and_then(|device| remote_defaults(device, cx));
        let Some(launch) = self.launch.as_mut() else {
            return;
        };
        launch.set_remote(remote, window, cx);
    }

    /// EXP-836: why the machine a ▶ REQUESTED cannot take this run, for the
    /// options line — the run goes to the fallback machine, so saying which and
    /// why beats silently starting somewhere else
    /// ([`queries::requested_device_note`], web `deviceRequestNote`).
    fn device_request_note(&self, cx: &App) -> Option<SharedString> {
        let collections = Store::try_global(cx)?.collections().clone();
        let rows = collections.devices.read(cx);
        queries::requested_device_note(
            &self.device.devices,
            self.device.requested.as_deref(),
            rows.iter(),
            navigation::shapes_ready(cx),
            chrono::Utc::now().timestamp_millis(),
        )
        .map(SharedString::from)
    }

    /// EXP-696: the sticky pick whose machine has left the candidate list.
    fn offline_pick(&self) -> Option<&str> {
        if self.device.resolved || self.device.device_id.is_none() {
            return None;
        }
        Some(self.device.label.as_deref().unwrap_or("The selected device"))
    }

    fn selected_device(&self) -> Option<&queries::LaunchDevice> {
        let device_id = self.device.device_id.as_deref()?;
        self.device
            .devices
            .iter()
            .find(|device| device.device_id == device_id)
    }

    /// The settled machine when it is NOT this one (its synced row answers
    /// the readiness questions this process cannot).
    fn remote_device(&self) -> Option<&queries::LaunchDevice> {
        self.selected_device().filter(|device| !device.is_own)
    }

    /// EXP-749/EXP-773: the target has the agent but cannot speak ACP with
    /// it — a muted line beside the blocker, never a blocker on its own.
    fn no_session_note(&self) -> Option<SharedString> {
        let device = self.remote_device()?;
        // #EXP-2746: a phone runs its `local` agent, never over ACP.
        if device.local.is_some() {
            return None;
        }
        let agent = self.launch_ref().agent;
        launch_options::cannot_run_session(&device.acp_agents, agent).then(|| {
            format!("{} can't run {} sessions.", device.label, agent.label()).into()
        })
    }

    /// EXP-1196: the picked agent's run gate on the picked machine as ONE
    /// readiness row (`device_readiness::blocking_row`: Git when Git fails,
    /// else that agent's row), with the remote target when the machine is
    /// not this one. `None` = no block for it (an older build's NULL doctor,
    /// the first local run not landed) or nothing against the agent there.
    fn readiness_blocker(
        &self,
        cx: &App,
    ) -> Option<(device_readiness::ReadinessRow, Option<(String, SharedString)>)> {
        let launch = self.launch.as_ref()?;
        // #EXP-2746: a phone that advertises `local` is ready (web
        // `deviceAgentNotReady`); its doctor item only says the status.
        if launch.local().is_some() {
            return None;
        }
        match self.remote_device() {
            Some(device) => {
                let store = Store::try_global(cx)?;
                let rows = store.collections().devices.read(cx);
                let row = rows.get(&device.row_id)?;
                let doctor = device_readiness::parse(row.doctor.as_ref())?;
                let row = device_readiness::blocking_row(&doctor, launch.agent, false)?;
                Some((row, Some((device.device_id.clone(), device.label.clone().into()))))
            }
            None => {
                let hub = CodingHub::global_ref(cx)?;
                let hub = hub.read(cx);
                let doctor = hub.doctor.device.as_ref()?;
                Some((device_readiness::blocking_row(doctor, launch.agent, true)?, None))
            }
        }
    }

    /// EXP-1375: the picked machine's low-disk row when nothing blocks the
    /// start there (`device_readiness::warning_row`), with the remote target
    /// like [`Self::readiness_blocker`]. Never a blocker.
    fn readiness_warning(
        &self,
        cx: &App,
    ) -> Option<(device_readiness::ReadinessRow, Option<(String, SharedString)>)> {
        self.launch.as_ref()?;
        match self.remote_device() {
            Some(device) => {
                let store = Store::try_global(cx)?;
                let rows = store.collections().devices.read(cx);
                let row = rows.get(&device.row_id)?;
                let doctor = device_readiness::parse(row.doctor.as_ref())?;
                let row = device_readiness::warning_row(&doctor, false)?;
                Some((row, Some((device.device_id.clone(), device.label.clone().into()))))
            }
            None => {
                let hub = CodingHub::global_ref(cx)?;
                let hub = hub.read(cx);
                let doctor = hub.doctor.device.as_ref()?;
                Some((device_readiness::warning_row(doctor, true)?, None))
            }
        }
    }

    /// The readiness row under the composer's wiring (THIS device: every
    /// action; another: the remote ones only).
    pub(crate) fn readiness_row_props(
        target: Option<(String, SharedString)>,
        cx: &App,
    ) -> device_readiness::BlockProps {
        match target {
            None => device_readiness::local_props(cx),
            Some((device_id, label)) => device_readiness::remote_props(device_id, label),
        }
    }

    // ── the gate ──────────────────────────────────────────────────────────

    fn composer_placeholder(&self) -> SharedString {
        placeholder_for_subject(&self.subject)
    }

    /// Re-hint the field when the subject (or the picked action's synced
    /// hint) changed — set only on a change so the input is not notified on
    /// every paint.
    fn sync_placeholder(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        // #EXP-2696: the hint follows the selected tab.
        let next = self.tab_placeholder(cx);
        if self.placeholder != next {
            self.placeholder = next.clone();
            self.input
                .update(cx, |state, cx| state.set_placeholder(next, window, cx));
        }
    }

    fn subject_kind(&self) -> SubjectKind {
        match &self.subject {
            Subject::None => SubjectKind::Chat,
            Subject::Issues(issues) => SubjectKind::Issues {
                count: issues.checked.len(),
            },
            Subject::Action(_) => SubjectKind::Action,
        }
    }

    /// Why the submit is disabled right now;    /// Why the submit is disabled right now; `None` = launchable. The order
    /// is the deleted dialog's: the machine, then the tooling, then the
    /// picked MCP servers, then the subject's own rules.
    fn launch_blocker(&self, cx: &mut App) -> Option<SharedString> {
        if self.sending || self.uploading_early {
            return Some("Uploading images…".into());
        }
        if self.team_id.is_none() {
            return Some("Sign in and wait for sync before starting a session.".into());
        }
        // #EXP-2974: a target that is gone says so, one that is not in yet
        // holds the send quietly; nothing goes to another.
        if !self.on_issue_tab(cx) {
            let tabs = self.new_tabs(cx);
            if let Some(notice) = tabs.notice {
                return Some(notice.into());
            }
            if !self.target_ready(cx) {
                return Some(chat_launch::TARGET_HELD.into());
            }
        }
        // NEW-3: a DM runs on the agent's own device and login: the
        // composer's machine and its readiness never gate it.
        if self.to_agent(cx) {
            // EXP-1450: chipped issues ride as the message's `issueIds`, so
            // they are a message on their own (web: only the subject gates).
            if let Subject::Issues(issues) = &self.subject {
                return chat_launch::issue_count_blocker(issues.checked.len()).map(Into::into);
            }
            let text = self.input.read(cx).value().to_string();
            return chat_launch::text_blocker(&SubjectKind::Agent, &text, self.images.len())
                .map(Into::into);
        }
        if self.scope_open() && crate::teams_pick::several_teams(cx) {
            return Some(domain::scope_picker::SCOPE_PICKER.copy.choose_team.clone().into());
        }
        let Some(launch) = self.launch.as_ref() else {
            return Some("Checking local tools…".into());
        };
        if let Some(label) = self.offline_pick() {
            return Some(
                format!("{label} is offline — reconnect it or pick another device.").into(),
            );
        }
        // EXP-696: the LOCAL tooling gate applies to a local run only.
        match self.remote_device() {
            // #EXP-2746: a phone runs its `local` agent (a candidate only
            // while it advertises it).
            Some(device) if device.local.is_some() && launch.local().is_some() => {}
            Some(device) => {
                if !device.agents.contains(&launch.agent) {
                    // EXP-1196: the machine's own row says why, when it
                    // sent one.
                    if let Some((row, _)) = self.readiness_blocker(cx) {
                        return Some(device_readiness::summary(&row).into());
                    }
                    return Some(
                        format!("{} can't run {}.", device.label, launch.agent.label()).into(),
                    );
                }
            }
            None => {
                let gated_agent = launch.agent;
                let report = CodingHub::global_ref(cx).and_then(|hub| hub.read(cx).doctor.report.clone());
                match report.as_ref() {
                    None => return Some("Checking local tools…".into()),
                    Some(report) => {
                        if let Some(failed) = report.first_failure_for(gated_agent) {
                            if let Some((row, _)) = self.readiness_blocker(cx) {
                                return Some(device_readiness::summary(&row).into());
                            }
                            return Some(
                                failed
                                    .error
                                    .clone()
                                    .unwrap_or_else(|| format!("{} is not available", failed.tool))
                                    .into(),
                            );
                        }
                    }
                }
            }
        }
        let text = self.input.read(cx).value().to_string();
        let kind = self.subject_kind();
        match &self.subject {
            Subject::None => chat_launch::text_blocker(&kind, &text, self.images.len()).map(Into::into),
            Subject::Action(_) => {
                if !self.actions_ready {
                    return Some(chat_launch::ACTIONS_LOADING.into());
                }
                if self.selected_action().is_none() {
                    return Some("Select a prompt.".into());
                }
                chat_launch::text_blocker(&kind, &text, self.images.len()).map(Into::into)
            }
            Subject::Issues(issues) => {
                if let Some(reason) = chat_launch::issue_count_blocker(issues.checked.len()) {
                    return Some(reason.into());
                }
                let picked = self.chat_repo.as_ref().map(|repo| repo.id.as_str());
                chat_launch::repo_blocker(&issues.rows, &issues.checked, &issues.repos, picked).map(Into::into)
            }
        }
    }

    /// The launch options as picked. EXP-1294: every subject (an action
    /// too: actions are saved prompts) takes the composer's MCP pick.
    fn options(&self, cx: &App) -> LaunchOptions {
        self.launch_ref().options(cx)
    }

    // ── send ──────────────────────────────────────────────────────────────

    /// The submit: upload the staged images to the TEAM route (sequential,
    /// idempotent), then start.
    fn send(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        // #EXP-2696: the Issue tab's primary action is Create.
        if self.on_issue_tab(cx) {
            self.create_issue(window, cx);
            return;
        }
        // EXP-1271: pending = inert (an Enter mid-start sends nothing).
        if self.launch_blocker(cx).is_some() || self.sending || self.starting.is_some() {
            return;
        }
        let text = self.input.read(cx).value().to_string();
        // EXP-1537: the field stays editable while the start is in flight;
        // what lands takes out only what was sent (`composer_send`).
        self.sent = self.images.content(text.clone());
        if self.images.is_empty() {
            self.start(text, Vec::new(), window, cx);
            return;
        }
        // #EXP-1714: a message to an agent uploads into ITS team (the global
        // Assistant's personal team, where its chat claims them).
        let Some(team_id) = self.send_team(cx) else {
            return;
        };
        // #EXP-2696: an early upload of another team goes up again here.
        let teams = self.upload_teams.clone();
        self.images.forget_uploads(|id| teams.get(id).is_some_and(|team| *team == team_id));
        let Some(transport) = queries::attachment_transport(cx) else {
            crate::action_error::failed_action("upload", "the attachment", None, cx);
            return;
        };
        let jobs = self.images.jobs();
        let file_keys = composer_images::file_keys(&jobs);
        // EXP-1537: the send as it stands now, for when the composer is gone
        // by the time the uploads land (the start then goes out without it).
        let detached = self.start_input(&text, Vec::new(), cx).ok().and_then(|(input, _)| {
            let trpc = queries::trpc_client(cx)?;
            let plan = crate::sealing::plan_send(&input, cx);
            Some((input, plan, trpc))
        });
        let epoch = self.send_epoch;
        self.sending = true;
        self.notice = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    composer_images::upload_all(jobs, |filename, content_type, bytes| {
                        transport.upload_team_session_file(&team_id, filename, content_type, bytes)
                    })
                })
                .await;
            let alive = this.update_in(cx, |this, window, cx| {
                this.sending = false;
                // The draft this upload was for already landed (a late
                // answer of its earlier send): it is consumed.
                if this.send_epoch != epoch {
                    cx.notify();
                    return;
                }
                match &outcome {
                    Ok(resolved) => {
                        this.images.note_uploaded(resolved);
                        // The subject may have moved under the upload: the
                        // gate runs again. The uploads stay noted for the
                        // retry.
                        if let Some(blocker) = this.launch_blocker(cx) {
                            this.notice = Some(blocker);
                            cx.notify();
                            return;
                        }
                        // The embeds name the uploads; the send carries the
                        // text and the ids apart.
                        // The picks as Send found them, like the detached
                        // path below (composer-send.json).
                        let parsed = domain::image_message::parse_steer_message(
                            &composer_images::uploaded_message(&text, &file_keys, resolved),
                        );
                        let mut attachment_ids = parsed.attachment_ids;
                        attachment_ids.extend(parsed.files.into_iter().map(|file| file.id));
                        this.start(parsed.text, attachment_ids, window, cx);
                    }
                    Err((resolved, error)) => {
                        // Keep what landed so a retry uploads only the rest.
                        this.images.note_uploaded(resolved);
                        log::warn!("[ui] home composer upload failed: {error}");
                        // FEED-79: a failed upload is the error toast; Retry
                        // sends again (only the rest uploads).
                        let composer = cx.entity().downgrade();
                        crate::action_error::failed_action_with_retry(
                            "upload",
                            "the attachment",
                            None,
                            move |window, cx| {
                                let _ = composer.update(cx, |this, cx| this.send(window, cx));
                            },
                            cx,
                        );
                    }
                }
                cx.notify();
            });
            // EXP-1537: a send outlives its screen: the composer closed under
            // the uploads, so the start goes out on its own.
            if alive.is_ok() {
                return;
            }
            let (Ok(resolved), Some((mut input, plan, trpc))) = (outcome, detached) else {
                return;
            };
            let parsed = domain::image_message::parse_steer_message(&composer_images::uploaded_message(
                &text, &file_keys, &resolved,
            ));
            let mut attachment_ids = parsed.attachment_ids;
            attachment_ids.extend(parsed.files.into_iter().map(|file| file.id));
            let text = parsed.text.trim();
            input.text = (!text.is_empty()).then(|| text.to_string());
            input.attachment_ids = Some(attachment_ids).filter(|ids| !ids.is_empty());
            let result = cx
                .background_executor()
                .spawn(async move { crate::sealing::send_blocking(&trpc, &input, &plan) })
                .await;
            if let Err(err) = result {
                let _ = cx.update(|_, cx| crate::action_error::failed_action_err("start", "the session", &err, cx));
            }
        })
        .detach();
    }

    /// The `sessions.send` a start makes: an agent picked in the row = ONE
    /// send into the viewer's conversation with it (S-3), else a new root on
    /// the picked device with the subject, the text, the uploads and the
    /// options.
    fn start_input(
        &self,
        text: &str,
        attachment_ids: Vec<String>,
        cx: &App,
    ) -> Result<(api::sessions::SendInput, StartRoute), StartBlocked> {
        let Some(team_id) = self.team_id.clone() else {
            return Err(StartBlocked::Silent);
        };
        // #EXP-2974: only ever the lit target.
        if !self.target_ready(cx) {
            return Err(StartBlocked::Silent);
        }
        // S-3: an agent picked in the row = ONE sessions.send({agentId})
        // into the viewer's conversation with it; EXP-1450: the chipped
        // issues are forwarded as its `issueIds` (web `buildSendInput`).
        if let Some(agent) = self.selected_agent(cx) {
            let mut input = agent_forward_input(&team_id, &agent.id, &self.subject, text, attachment_ids);
            // #EXP-2782: no `scopeTeamIds`: the Assistant has no team scope
            // (every team), and no other agent ever had one.
            // #FEED-316 (`computerUse.sendCases`): the turn's Computer use
            // pick rides only where it differs from the conversation's.
            input.computer_use = self.agent_computer_use(cx).and_then(|(on, seed)| {
                launch_options::computer_use_send_key(launch_options::ComputerUseTarget::Agent, true, on, Some(seed))
            });
            // #EXP-2696 (new-composer.json `bottomRow.agent`): a model picked
            // for an agent that pins none.
            if agent.model.is_none() {
                input.model = self.agent_models.get(&agent.id).cloned();
            }
            return Ok((input, StartRoute::Agent(agent.id)));
        }
        let Some(device_id) = self.selected_device().map(|device| device.device_id.clone()) else {
            return Err(StartBlocked::Failed("Pick a device to start the session on.".into()));
        };
        let subject = match &self.subject {
            Subject::None => StartSubject {
                repository_id: self.chat_repo.as_ref().map(|repo| repo.id.clone()),
                ..Default::default()
            },
            Subject::Issues(issues) => StartSubject {
                // The picker's order: the session lists them as picked.
                issue_ids: issues
                    .rows
                    .iter()
                    .filter(|row| issues.checked.contains(&row.issue_id))
                    .map(|row| row.issue_id.clone())
                    .collect(),
                repository_id: chat_launch::issues_repository(&issues.checked, &issues.repos, self.chat_repo.as_ref().map(|repo| repo.id.as_str())),
                ..Default::default()
            },
            Subject::Action(subject) => {
                if self.selected_action().is_none() {
                    return Err(StartBlocked::Silent);
                }
                StartSubject {
                    prompt_id: Some(subject.action_id.clone()),
                    ..Default::default()
                }
            }
        };
        // #EXP-2746 (phone-runner.json): a phone runs `local` on its model
        // and nothing else rides.
        if let Some(local) = self.launch_ref().local() {
            let input = chat_launch::local_send_input(&team_id, &device_id, &local.model, subject, text, attachment_ids);
            return Ok((input, StartRoute::Root));
        }
        let mut input = chat_launch::send_input(
            &team_id,
            &device_id,
            &self.options(cx),
            subject,
            text,
            attachment_ids,
        );
        // #EXP-1660: the "+" › Skills pick, only while non-empty.
        input.skill_ids = self.launch_ref().skill_ids();
        // #EXP-2772 (design-systems.json `pickCases`): the Design pick rides
        // only while it differs from the default.
        input.design_system_pick = self.design_pick(cx).and_then(|pick| pick.send);
        Ok((input, StartRoute::Root))
    }

    /// EXP-1294: start the session — ONE `sessions.send` for a new root in
    /// the ACTIVE team on the picked device ([`Self::start_input`]). The
    /// page lands on the root the send answers; a dialog closes and lands
    /// its opener there.
    fn start(
        &mut self,
        text: String,
        attachment_ids: Vec<String>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        // EXP-1271: a start in flight keeps the send inert.
        if self.starting.is_some() {
            return;
        }
        let (input, route) = match self.start_input(&text, attachment_ids, cx) {
            Ok(start) => start,
            Err(StartBlocked::Silent) => return,
            Err(StartBlocked::Failed(message)) => {
                self.start_failed(message, cx);
                return;
            }
        };
        let Some(trpc) = queries::trpc_client(cx) else {
            match route {
                StartRoute::Agent(_) => {
                    self.message_failed(Some("Sign in and wait for sync before sending.".to_string()), cx)
                }
                StartRoute::Root => {
                    self.start_failed("Sign in and wait for sync before starting a session.".into(), cx)
                }
            }
            return;
        };
        let plan = crate::sealing::plan_send(&input, cx);
        if let StartRoute::Agent(agent_id) = route {
            self.send_to_agent(agent_id, input, plan, trpc, window, cx);
            return;
        }
        let generation = self.begin_starting(window, cx);
        let team_id = self.team_id.clone().unwrap_or_default();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::sealing::send_blocking(&trpc, &input, &plan) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(output) => {
                    crate::scope_pill::record(crate::scope_pill::Surface::Chat, &team_id, None, cx);
                    // Read before `start_landed` closes a dialog composer.
                    let in_dialog = this.in_dialog();
                    if this.start_landed(generation, window, cx) {
                        let session_id = output.session_id;
                        // A dialog has closed itself by now: the root opens
                        // in the window its play button was pressed in, ON
                        // TOP of what it showed (Back returns there); the
                        // Home page gives way to the root it started.
                        navigation::defer_in_result_window(window, cx, move |window, cx| {
                            let screen = Screen::Chat { session_id };
                            if in_dialog {
                                navigation::navigate(window, cx, screen);
                            } else {
                                navigation::navigate_replace(window, cx, screen);
                            }
                        });
                    }
                }
                Err(err) => {
                    // A late failure after the timeout toast says nothing
                    // more; an in-time one is the error toast.
                    let in_time = this
                        .starting
                        .as_ref()
                        .is_some_and(|starting| starting.generation == generation);
                    if let Some(late) = this.late.take_if(|late| late.generation == generation) {
                        late.dismiss_toast(cx);
                    }
                    if in_time {
                        this.end_starting(generation, cx);
                        this.start_failed(err.user_message().into(), cx);
                    }
                }
            });
        })
        .detach();
    }

    /// NEW-3 — a message to `agent_id`: ONE `sessions.send({teamId, agentId,
    /// text, attachmentIds})` into the caller's DM with it (created on
    /// first use), then the agent's conversation opens (`Screen::Agent`,
    /// what the rail's agent row opens). A failure = `Couldn't send the
    /// message` with Retry.
    fn send_to_agent(
        &mut self,
        agent_id: String,
        input: api::sessions::SendInput,
        plan: crate::sealing::SendPlan,
        trpc: api::TrpcClient,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let generation = self.begin_starting(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::sealing::send_blocking(&trpc, &input, &plan) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(output) => {
                    let in_dialog = this.in_dialog();
                    if this.start_landed(generation, window, cx) {
                        // NEW-6: the agent's page shows the caller's
                        // conversation (the send created or reused it).
                        let _ = output.session_id;
                        navigation::defer_in_result_window(window, cx, move |window, cx| {
                            let screen = Screen::Agent { agent_id };
                            if in_dialog {
                                navigation::navigate(window, cx, screen);
                            } else {
                                navigation::navigate_replace(window, cx, screen);
                            }
                        });
                    }
                }
                Err(err) => {
                    let in_time = this
                        .starting
                        .as_ref()
                        .is_some_and(|starting| starting.generation == generation);
                    if let Some(late) = this.late.take_if(|late| late.generation == generation) {
                        late.dismiss_toast(cx);
                    }
                    if in_time {
                        this.end_starting(generation, cx);
                        this.message_failed(Some(err.user_message().to_string()), cx);
                    }
                }
            });
        })
        .detach();
    }

    /// NEW-3 (web `failedAction('send', 'the message')`): a DM that did not
    /// go out is the error toast; Retry sends the kept draft again.
    fn message_failed(&mut self, message: Option<String>, cx: &mut gpui::Context<Self>) {
        crate::action_error::failed_action_with_retry(
            "send",
            "the message",
            message,
            self.retry_send(cx),
            cx,
        );
        cx.notify();
    }

    /// The session is on its way: the draft settles against `sent`
    /// (EXP-1537: text typed and files added meanwhile stay), the subject
    /// clears; a dialog composer closes itself.
    fn after_started(&mut self, sent: &ComposerContent, window: &mut Window, cx: &mut gpui::Context<Self>) {
        composer_images::settle_sent(&self.input, &mut self.images, sent, window, cx);
        // #FEED-219: the field the send leaves is written at once.
        // #EXP-2696: a send deletes the New composer's draft (what was typed
        // while it was out stays).
        let left = self.input.read(cx).value().to_string();
        if left.trim().is_empty() {
            self.discard_draft(window, cx);
        } else {
            self.draft.write_now(&left, cx);
        }
        self.sent_away = self.in_dialog();
        self.send_epoch += 1;
        self.notice = None;
        self.clear_subject(cx);
        // EXP-1037: a dialog composer has done its one job — the root opens
        // in the window the play button was pressed in (the navigation hands
        // back through `navigation::owner_window_for`).
        if self.in_dialog() {
            clear_open_dialog(cx.entity().entity_id(), cx);
            crate::native_dialog::close_dialog_window(window, cx);
        }
    }

    // ── images ────────────────────────────────────────────────────────────

    fn stage_images(
        &mut self,
        images: Vec<composer_images::StagedFile>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.notice = self.images.stage(images, &self.input, window, cx);
        // #EXP-2696: a pick uploads AT ONCE so the draft keeps it by id.
        self.upload_early(window, cx);
        cx.notify();
    }

    fn remove_image(&mut self, key: u64, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.images.remove(key, &self.input, window, cx);
        self.save_state(cx);
        cx.notify();
    }

    fn on_paste(
        &mut self,
        _: &gpui_component::input::Paste,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let images = composer_images::clipboard_images(cx);
        if images.is_empty() {
            return;
        }
        cx.stop_propagation();
        self.stage_images(images, window, cx);
    }

    // ── render pieces ─────────────────────────────────────────────────────

    /// EXP-1019/EXP-1037 — the composer's HEADLINE: the launcher's main
    /// element, with the text field below it reading as the secondary one.
    /// `Run` beside the action chip, `Implement` beside the issue chips
    /// ([`chat_launch::headline`], the shared contract's words).
    ///
    /// With NO subject there is no headline at all: the contract's "Ask the
    /// agent" is already the field's own placeholder right underneath, and
    /// the subject-less page is deliberately quiet.
    fn render_headline(&self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let kind = self.subject_kind();
        if matches!(kind, SubjectKind::Chat) {
            return None;
        }
        let chips = self.render_chips(cx)?;
        // #EXP-2696 (new-composer.json): no 'Implement …' line: the chips
        // alone, inside the card.
        let verb = "";
        // EXP-1551 (web launch-headline.tsx): the verb and the chips are ONE
        // wrapping row (`flex-wrap gap-x-2 gap-y-1.5`), so chips wrap onto
        // new lines under the verb. EXP-1155: 30 issue chips wrap into many
        // rows; past the cap they scroll in their own band, never the dialog.
        Some(
            crate::scroll_pane::capped_v_scroll(
                "chat-chips-scroll",
                &self.chips_scroll,
                px(CHIPS_MAX_H),
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(HEADLINE_GAP_X))
                    .gap_y(px(HEADLINE_GAP_Y))
                    .px_1()
                    .children((!verb.is_empty()).then(|| {
                        div()
                            .flex_shrink_0()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .child(verb)
                            .into_any_element()
                    }))
                    .children(chips),
            )
            .w_full()
            .into_any_element(),
        )
    }

    /// The subject chips: one per checked issue, or the action's one. They
    /// sit in the HEADLINE (EXP-1019), not in the card's leading slot.
    fn render_chips(&self, cx: &mut gpui::Context<Self>) -> Option<Vec<AnyElement>> {
        let muted = cx.theme().muted_foreground;
        let mut chips: Vec<AnyElement> = Vec::new();
        match &self.subject {
            Subject::None => return None,
            Subject::Issues(issues) => {
                for (ix, row) in issues
                    .rows
                    .iter()
                    .filter(|row| issues.checked.contains(&row.issue_id))
                    .enumerate()
                {
                    let issue_id = row.issue_id.clone();
                    // EXP-885: the ONE issue badge — the markdown editor's
                    // `#IDENT` chip, status glyph included. It used to be a
                    // `glass_pill` capsule with no status at all, so the same
                    // issue wore two different badges two panels apart.
                    chips.push(
                        crate::issue_chip::issue_chip(
                            ("chat-chip-issue", ix),
                            row.identifier.clone(),
                            row.title.clone(),
                        )
                        .status(row.resolved.clone())
                        .max_width(px(SUBJECT_CHIP_MAX_W))
                        .on_remove(
                            ("chat-chip-issue-remove", ix),
                            cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.toggle_issue(issue_id.clone(), false, window, cx);
                            }),
                        )
                        .into_any_element(),
                    );
                }
            }
            Subject::Action(_) => {
                let (name, icon) = match self.selected_action() {
                    Some(action) => (action.name.clone(), action.icon.clone()),
                    None => ("Action".to_string(), None),
                };
                // EXP-1551 (web subject-chips.tsx): capped like an issue
                // chip, the name ellipsizes, the ✕ always shows.
                chips.push(
                    glass_pill("chat-chip-action", PillSize::Sm, PillMode::Readonly, cx)
                        .max_w(px(SUBJECT_CHIP_MAX_W))
                        .pr_1()
                        .child(
                            div()
                                .flex_shrink_0()
                                .child(crate::icons::action_icon(icon.as_deref()).xsmall().text_color(muted)),
                        )
                        .child(div().min_w_0().truncate().text_xs().child(SharedString::from(name)))
                        .child(
                            crate::composer::composer_tool(
                                "chat-chip-action-remove",
                                registry::UI_CLOSE,
                                cx,
                            )
                            .tooltip("Remove")
                            .flex_shrink_0()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.clear_subject(cx);
                            })),
                        )
                        .into_any_element(),
                );
            }
        }
        Some(chips)
    }

    /// EXP-868: the open team pool behind the issue picker    /// EXP-868: the open team pool behind the issue picker, rebuilt only when
    /// the team or one of the collections it reads has moved.
    fn team_pool(&self, team_id: &str, cx: &App) -> Rc<Vec<IssueRow>> {
        let collections = Store::global(cx).collections();
        let key = TeamPoolKey {
            team_id: team_id.to_string(),
            issues: collections.issues.read(cx).revision(),
            boards: collections.boards.read(cx).revision(),
            issue_statuses: collections.issue_statuses.read(cx).revision(),
        };
        if let Some((cached_key, rows)) = self.team_pool.borrow().as_ref() {
            if *cached_key == key {
                return rows.clone();
            }
        }
        let rows = Rc::new(issue_picker::snapshot_rows(cx, team_id, &HashSet::new()));
        *self.team_pool.borrow_mut() = Some((key, rows.clone()));
        rows
    }

    /// The "+" → Implement issue › pool: the subject's rows (the picks and
    /// the repo-probe notes) or, with no issue subject yet, the team's open
    /// issues.
    fn implement_pool(
        &self,
        cx: &App,
    ) -> (Rc<Vec<IssueRow>>, HashSet<String>, HashMap<String, SharedString>) {
        match &self.subject {
            Subject::Issues(issues) => (
                issues.rows.clone(),
                issues.checked.clone(),
                issues
                    .rows
                    .iter()
                    .filter_map(|row| {
                        let note: SharedString = match issues.repos.get(&row.issue_id)? {
                            // #EXP-2171: no default: the server resolves it.
                            RepoState::Ready(None) => return None,
                            RepoState::Error(err) => format!("repository check failed: {err}").into(),
                            RepoState::Loading if issues.checked.contains(&row.issue_id) => {
                                "resolving repository…".into()
                            }
                            _ => return None,
                        };
                        Some((row.issue_id.clone(), note))
                    })
                    .collect(),
            ),
            _ => (
                self.lists_team(cx)
                    .as_deref()
                    .map(|team| self.team_pool(team, cx))
                    .unwrap_or_default(),
                HashSet::new(),
                HashMap::new(),
            ),
        }
    }

    /// Back to the field after a "+" submenu closed the menu.
    fn refocus_input(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.input.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// "+" → MCP servers ›: the team's servers behind the shared multi
    /// picker (EXP-792), opened by the menu row and anchored to the +
    /// (EXP-1249). A blocked server reads its reason as the second line and
    /// DIMS, but still toggles (the launch starts without it — a warning,
    /// never a blocker).
    /// N-6: whether this composer's pickers open in its flow — the dialog
    /// presentation (the host rule, `native_dialog::is_dialog_window`).
    fn inline_pickers(&self) -> bool {
        matches!(self.presentation, Presentation::Dialog)
    }

    /// N-6: the "+" menu's picker, INLINE in the card (the dialog). `None`
    /// on the page, or while no picker is open.
    fn inline_picker(&self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        if !self.inline_pickers() {
            return None;
        }
        match self.open_picker {
            Some(ComposerPicker::McpServers) => {
                let bounds = self.plus_tool_bounds.get();
                let fit = issue_picker::popover_fit(
                    bounds,
                    gpui::size(px(0.), px(0.)),
                    issue_picker::POPOVER_WANTED_HEIGHT,
                );
                self.mcp_picker_surface(div().w(px(0.)).h(px(0.)).into_any_element(), fit, cx)
            }
            Some(ComposerPicker::Skills) => {
                let bounds = self.plus_tool_bounds.get();
                let fit = issue_picker::popover_fit(
                    bounds,
                    gpui::size(px(0.), px(0.)),
                    issue_picker::POPOVER_WANTED_HEIGHT,
                );
                self.skills_picker_surface(div().w(px(0.)).h(px(0.)).into_any_element(), fit, cx)
            }
            None => None,
        }
    }

    /// #EXP-1660: "+" › Skills: the team's skills behind THE skills multi
    /// picker (the MCP servers picker's twin), anchored to the +.
    fn skills_picker_surface(
        &self,
        trigger: AnyElement,
        fit: (gpui::Anchor, gpui::Pixels),
        cx: &mut gpui::Context<Self>,
    ) -> Option<AnyElement> {
        let (skills, selected) = self.launch.as_ref()?.skills_menu();
        if skills.is_empty() {
            return None;
        }
        let view = cx.entity().downgrade();
        let on_close = self.picker_on_close(cx);
        let inline = self.inline_pickers();
        Some(
            crate::picker::deferred(move |window, cx| {
                crate::picker::skill_picker::skill_picker(
                    &skills,
                    selected.clone(),
                    trigger,
                    Rc::new(move |ids: Vec<String>, _window: &mut Window, cx: &mut App| {
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |this, cx| {
                                Self::launch_access(this).set_skills_selected(ids);
                                cx.notify();
                            });
                        }
                    }),
                )
                .id("chat-skills-picker")
                .open(on_close)
                .fit(fit)
                .inline_if(inline)
                .render(window, cx)
            })
            .into_any_element(),
        )
    }

    fn mcp_picker_surface(
        &self,
        trigger: AnyElement,
        fit: (gpui::Anchor, gpui::Pixels),
        cx: &mut gpui::Context<Self>,
    ) -> Option<AnyElement> {
        let (servers, selected) = self.launch.as_ref()?.mcp_menu();
        if servers.is_empty() {
            return None;
        }
        let view = cx.entity().downgrade();
        let on_close = self.picker_on_close(cx);
        let inline = self.inline_pickers();
        Some(crate::picker::mcp_server_picker::composer_mcp_picker(
            &servers,
            selected,
            trigger,
            Rc::new(move |ids: Vec<String>, _window: &mut Window, cx: &mut App| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |this, cx| {
                        Self::launch_access(this).set_mcp_selected(ids);
                        cx.notify();
                    });
                }
            }),
            on_close,
            fit,
            inline,
        ))
    }

    /// EXP-1249: what a "+"-opened picker runs as it closes — stop mounting
    /// it and hand the caret back to the field.
    fn picker_on_close(&self, cx: &mut gpui::Context<Self>) -> crate::picker::PickerOnClose {
        let view = cx.entity().downgrade();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            if let Some(view) = view.upgrade() {
                view.update(cx, |this, cx| {
                    this.open_picker = None;
                    this.input.read(cx).focus_handle(cx).focus(window, cx);
                    cx.notify();
                });
            }
        })
    }

    /// EXP-1249: a "+" menu row opens `picker` (anchored to the +).
    fn open_composer_picker(&mut self, picker: ComposerPicker, cx: &mut gpui::Context<Self>) {
        self.open_picker = Some(picker);
        cx.notify();
    }

    /// EXP-1249 — the composer's ONE tool: the "+" and its menu, plus the
    /// picker one of its rows opened, hung off a zero-width anchor at the
    /// +'s left edge so it opens exactly where the menu did.
    fn plus_tool(&self, window: &Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let bounds = self.plus_tool_bounds.get();
        let viewport = window.viewport_size();
        let menu_fit = issue_picker::popover_fit(bounds, viewport, PLUS_MENU_WANTED_HEIGHT);
        let picker_fit =
            issue_picker::popover_fit(bounds, viewport, issue_picker::POPOVER_WANTED_HEIGHT);
        let options = self.launch.as_ref().map(|launch| launch.composer_menu(cx));
        let temporary = !self.to_agent(cx);
        // #FEED-316: a message to the picked agent's Computer use toggle.
        let agent_computer_use = self.agent_computer_use(cx).map(|(on, _)| on);
        let runner = self.runner_menu(cx);
        // EXP-1259 (DEV-ONLY, `EXP_DEV_COMPOSER_MENU=implement-issue`, EXP-1551
        // `temporary`): the
        // home page opens its "+" menu once, on the first render that has
        // the full menu (the launch cluster), synced issues, a measured +
        // and (NEW-39) the team's MCP servers loaded: the menu is built when
        // it opens, so a list landing later would photograph without its
        // MCP servers row (web's capture hovers after the page settled).
        // N-6: `dialog-implement-issue` is the dialog's turn (its menu opens
        // in a menu window over the dialog, `composer-dialog-menu`).
        let dev_open = options.is_some()
            // #EXP-2772: `design` waits for a Temporary session (a device
            // tab) whose team has a published system.
            && (!crate::screens::dev_composer_menu_design()
                || (temporary && runner.design.as_ref().is_some_and(|design| design.visible)))
            && bounds.size.width > px(0.)
            && crate::navigation::shapes_ready(cx)
            && self.mcp.is_some()
            && crate::screens::take_dev_composer_menu(
                matches!(self.presentation, Presentation::Dialog),
                bounds,
                cx.entity_id(),
                cx,
            );
        let content_key = runner.content_key()
            ^ u64::from(options.is_some())
            ^ (u64::from(temporary) << 1)
            ^ (agent_computer_use.map_or(0, |on| 4 | u64::from(on)) << 2)
            // #FEED-345: the open menu's switch follows its flip (it stays open).
            ^ (options.as_ref().and_then(|options| options.computer_use).map_or(0, |on| 4 | u64::from(on)) << 5);
        let dev_steps = if crate::screens::dev_composer_menu_context() {
            2
        } else if crate::screens::dev_composer_menu_design() {
            // #EXP-2772: Down to the Design row (separators skipped).
            dev_design_steps(options.as_ref(), &runner, temporary, agent_computer_use)
        } else {
            usize::from(!crate::screens::dev_composer_menu_temporary())
        };
        let view = cx.entity().downgrade();
        let trigger = crate::composer::composer_tool("chat-tool-plus", registry::UI_ADD, cx)
            .tooltip(PLUS_TOOLTIP)
            .disabled(self.sending);
        let menu = crate::controls::PointerMenu::new("chat-tool-plus-menu", trigger, {
            move |menu, window, cx| {
                plus_menu(menu, &view, options.as_ref(), &runner, temporary, agent_computer_use, window, cx)
            }
        })
        .anchor(menu_fit.0)
        .wanted_height(PLUS_MENU_WANTED_HEIGHT)
        .live(content_key)
        .dev_open(dev_open)
        // EXP-1551: `temporary` opens at the root, no row lit.
        // #EXP-2696: `context` lights the Issue row (second, after Photo or
        // file), its multi-pick page open beside it.
        .dev_steps(dev_steps);

        // The picker's anchor: as tall as the + (the fit measures the room
        // above from it), no width, nothing to hit. N-6: the dialog mounts
        // it INLINE in the card instead (`inline_picker`).
        let anchor = || div().w(px(0.)).h(bounds.size.height.max(px(24.))).into_any_element();
        let picker = match self.open_picker {
            Some(ComposerPicker::McpServers) if !self.inline_pickers() => {
                self.mcp_picker_surface(anchor(), picker_fit, cx)
            }
            Some(ComposerPicker::Skills) if !self.inline_pickers() => {
                self.skills_picker_surface(anchor(), picker_fit, cx)
            }
            _ => None,
        };
        let slot = self.plus_tool_bounds.clone();
        let view_id = cx.entity_id();
        h_flex()
            .items_center()
            .children(picker)
            .child(
                div()
                    .child(menu)
                    // A + that moved repaints once so the menu and the
                    // pickers measure from where it is now (release review
                    // R5). Steady state: no notify.
                    .on_prepaint(move |bounds, _, cx| {
                        if slot.get() != bounds {
                            slot.set(bounds);
                            cx.notify(view_id);
                        }
                    }),
            )
            .into_any_element()
    }

    /// #EXP-2772 (design-systems.json `composerPick`): the "+" › Design row
    /// of a new session off the synced shapes: the team's systems, its
    /// default and the picked repository's override; `None` = no team.
    pub(crate) fn design_pick(&self, cx: &App) -> Option<domain::design_systems::ComposerPick> {
        use domain::design_systems::{composer_pick, PickSystem, RepositoryOverride};
        let team_id = self.team_id.as_deref()?;
        let store = sync::Store::try_global(cx)?;
        let collections = store.collections();
        let systems: Vec<PickSystem> = collections
            .design_systems
            .read(cx)
            .iter()
            .filter(|row| row.team_id.as_deref() == Some(team_id))
            .map(|row| PickSystem { id: row.id.clone(), name: row.name.clone(), published_version: row.published_version.unwrap_or(0) })
            .collect();
        let team_default = crate::settings::design_systems::team_default(cx, team_id);
        let repository = self.chat_repo.as_ref().and_then(|repo| {
            let defaults = collections.design_system_defaults.read(cx);
            let row = defaults.iter().find(|row| row.repository_id.as_deref() == Some(repo.id.as_str()))?;
            Some(match row.state.as_deref() {
                Some("none") => RepositoryOverride::None,
                Some("pinned") => RepositoryOverride::Pinned {
                    design_system_id: row.design_system_id.clone().unwrap_or_default(),
                    version: row
                        .version_id
                        .as_deref()
                        .and_then(|id| collections.design_system_versions.read(cx).get(id).and_then(|version| version.number))
                        .unwrap_or(0),
                },
                _ => RepositoryOverride::Inherit,
            })
        });
        let picked = self.design_picked.as_ref().filter(|(team, _)| team == team_id).map(|(_, value)| value.as_str());
        Some(composer_pick(&systems, team_default.as_deref(), repository.as_ref(), picked))
    }

    /// #EXP-2772: a "+" › Design pick (this team's).
    pub(crate) fn pick_design_system(&mut self, value: String) {
        if let Some(team) = self.team_id.clone() {
            self.design_picked = Some((team, value));
        }
    }

    /// S-3: the Device / Account / Model / Repository submenus' state (the
    /// options line's pins moved into the "+").
    fn runner_menu(&self, cx: &mut gpui::Context<Self>) -> RunnerMenu {
        let mut runner = RunnerMenu {
            devices: self
                .device
                .devices
                .iter()
                // #EXP-2231: THE sandbox badge of a shared device.
                .map(|device| (device.device_id.clone(), device.label.clone(), crate::device_sandbox::device_id_badge(&device.device_id, cx), device.description.clone()))
                .collect(),
            device_picked: self.device.device_id.clone(),
            repos: self.team_repos.clone(),
            repo_picked: self.chat_repo.as_ref().map(|repo| repo.id.clone()),
            prompts: self.actions.iter().map(crate::slash_commands::SlashPrompt::from).collect(),
            design: self.design_pick(cx),
            ..RunnerMenu::default()
        };
        if let Some(launch) = self.launch.as_ref() {
            runner.accounts = launch.account_options(cx);
            runner.account_picked = launch.account_key();
            match launch.local() {
                // #EXP-2746: a phone's models, each disabled until it holds it.
                Some(local) => {
                    runner.local_models = local.runner.models.clone();
                    runner.model_picked = local.model.clone();
                }
                None => {
                    let (models, picked) = launch.model_menu(cx);
                    runner.models = models;
                    runner.model_picked = picked;
                }
            }
        }
        runner
    }

}

impl Focusable for ChatScreenView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ChatScreenView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "ChatScreenView").entered();
        self.sync_team(window, cx);
        self.ensure_launch(window, cx);
        self.sync_placeholder(window, cx);
        // The seed: a play button (or the dev route) may have navigated here
        // with one. It is consumed only once the team is known and the
        // shapes have synced — a seed taken on the first paint of a cold
        // start would resolve no issue rows and be lost.
        if self.team_id.is_some() && navigation::shapes_ready(cx) {
            crate::tab_probe::content("home", window);
            // EXP-1037: a DIALOG composer carries its own seed (its window
            // has no pending-seed nav of its own); the page takes the nav's.
            let seed = self
                .dialog_seed
                .take()
                .or_else(|| navigation::take_pending_chat_seed(&self.nav, cx));
            if let Some(seed) = seed {
                self.apply_seed(seed, window, cx);
            }
            // #EXP-2696: the New composer's team, its restored draft, its tab.
            self.settle_filter_team(window, cx);
            self.restore_draft(window, cx);
            self.dev_tab(cx);
            self.settle_tab(window, cx);
            // EXP-1557 (DEV-ONLY, `EXP_DEV_COMPOSER_TEXT`): the page types
            // the capture's text once its mention source (the team) is set.
            // #EXP-2696: once the drafts caught up (a restored draft first,
            // then the capture's text).
            // #EXP-2841: `EXP_DEV_DIALOG=new` hands these hooks to the
            // floating composer.
            if self.in_dialog() == crate::screens::dev_new_composer_dialog() && crate::composer_drafts::ready(cx) {
                if self.in_dialog() && !self.expanded && crate::screens::take_dev_composer_expanded() {
                    self.toggle_expanded(window, cx);
                }
                // EXP-1649 (DEV-ONLY, `EXP_DEV_COMPOSER_ISSUES`): web's
                // `/agent?issues=` — the issues chipped on the page itself.
                if let Some(issue_ids) = crate::screens::take_dev_composer_issues() {
                    self.apply_seed(ChatSeed::issues(issue_ids), window, cx);
                }
                if let Some(text) = crate::screens::take_dev_composer_text() {
                    // #EXP-2696: the capture's text alone: a draft the cache
                    // showed at boot (deleted since) never prefixes it.
                    self.input.update(cx, |input, cx| input.set_value("", window, cx));
                    self.input.read(cx).focus_handle(cx).focus(window, cx);
                    self.mention.update(cx, |mention, cx| mention.dev_type(&text, window, cx));
                    // EXP-1558: `/` opens the prompts menu (the
                    // `composer-slash-menu` capture) off the synced prompts,
                    // Change event or not.
                    self.refresh_actions(window, cx);
                    self.refresh_slash(cx);
                }
                // #EXP-2900 (DEV-ONLY, `EXP_DEV_COMPOSER_ATTACHMENTS`): the
                // capture's picks, staged as a pick would (after the text,
                // so the markers follow it at the caret).
                if let Some(files) = crate::screens::take_dev_composer_attachments() {
                    self.input.read(cx).focus_handle(cx).focus(window, cx);
                    self.stage_images(files, window, cx);
                }
            }
        }
        match self.presentation {
            Presentation::Page => self.render_page(window, cx),
            Presentation::Dialog => self.render_dialog(window, cx),
        }
    }
}

impl ChatScreenView {
    /// EXP-1019/EXP-1037 — THE launcher: the headline, the composer card, the
    /// options row and the notes under it. Byte-identical in both
    /// presentations; only the chrome around it differs.
    fn render_launcher(
        &mut self,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        // #EXP-2079: the lists follow the agent row's and the Teams pick.
        self.sync_list_team(window, cx);
        // NEW-39: retry the per-team fetches that found no tRPC client yet;
        // both return at once when the team already matches.
        self.ensure_mcp_loaded(cx);
        self.ensure_repos_loaded(cx);
        let mcp = self.mcp_options();
        // #EXP-1660: the team's skills, live off the synced shape.
        let skills: Vec<launch_options::SkillOption> = self
            .team_id
            .as_deref()
            .map(|team| queries::team_skills(cx, team).0.iter().map(launch_options::SkillOption::from).collect())
            .unwrap_or_default();
        let team_id = self.team_id.clone();
        if let Some(launch) = self.launch.as_mut() {
            launch.set_mcp_servers(mcp);
            launch.set_skills(team_id.as_deref(), skills);
        }
        // #EXP-1660 (DEV-ONLY, `EXP_DEV_COMPOSER_MENU=skills`): open the
        // Skills picker once the team's skills and the + are there.
        if matches!(self.presentation, Presentation::Page)
            && self.plus_tool_bounds.get().size.width > px(0.)
            && self.launch.as_ref().is_some_and(|launch| !launch.skills_menu().0.is_empty())
            && !self.to_agent(cx)
            && crate::screens::take_dev_skills_picker()
        {
            self.open_picker = Some(ComposerPicker::Skills);
        }

        let blocker = self.launch_blocker(cx);
        // EXP-1196: a device/agent failure renders as THE failing readiness
        // row (with its action) instead of a sentence.
        // NEW-3: a DM runs on the agent's own device: no machine notes.
        let to_agent = self.to_agent(cx);
        // #EXP-2974: a target that is gone or not in yet has no machine notes
        // either, only its own line.
        let tabs = self.new_tabs(cx);
        let target_notice = tabs.notice.clone().map(SharedString::from);
        let to_agent = to_agent || tabs.state != domain::new_composer::ComposerTargetState::Ready;
        // EXP-1375: else the low-disk warning row (the start stays enabled).
        let readiness = self
            .readiness_blocker(cx)
            .or_else(|| self.readiness_warning(cx))
            .filter(|_| !to_agent);
        let readiness_summary = readiness
            .as_ref()
            .map(|(row, _)| SharedString::from(device_readiness::summary(row)));
        let no_session_note = self
            .no_session_note()
            .filter(|_| readiness.is_none() && !to_agent);
        let request_note = self.device_request_note(cx).filter(|_| !to_agent);
        // EXP-827: ICON-ONLY — the ONE round send of `composer::glass_composer`
        // (the steer composer's button, same ring, same 32px hit box). The
        // label the web `submitLabel` mirrors is the TOOLTIP now: the composer
        // card is the page's only control, so a word beside the arrow only
        // repeated what the chips above it already say.
        let label = chat_launch::submit_label(&self.subject_kind());
        // #EXP-2696: the Issue tab's primary action is Create issue (a
        // labelled button); every other tab sends.
        let issue_tab = self.on_issue_tab(cx);
        let submit: AnyElement = if issue_tab {
            let title_empty = self.title.read(cx).value().trim().is_empty();
            Button::new(SharedString::from(domain::new_composer::NEW_COMPOSER.test_ids.action.clone()))
                .primary()
                .small()
                .label(crate::new_composer::create_label())
                .disabled(title_empty || self.creating || self.issue_board.is_none())
                .loading(self.creating)
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.create_issue(window, cx)))
                .into_any_element()
        } else {
            // EXP-1271: the PENDING face — inert from the first moment, the
            // spinner in the icon slot only after `feedback::PENDING_DELAY`.
            crate::composer::composer_submit(
                "chat-send",
                registry::UI_SUBMIT,
                blocker.is_some() || self.start_pending.active(),
                cx,
            )
            .tooltip(SharedString::from(label))
            .loading(self.sending || self.start_pending.shown())
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.send(window, cx)))
            .into_any_element()
        };
        // #EXP-2696: an issue's blockers are its own (a title, a board).
        let blocker = blocker.filter(|_| !issue_tab);
        // EXP-1019: the subject CHIPS moved out of the card into the
        // headline (NEW-2: a prompt has no typed inputs). EXP-1649: the `/`
        // menu is the web's popover ABOVE the card, left-aligned with it.
        let slash: Option<AnyElement> = self.render_slash(window, cx);
        let strip = (!self.images.is_empty()).then(|| {
            self.images
                .render_strip("chat-pending-remove", self.sending, Self::remove_image, cx)
        });
        // N-6: in the DIALOG the "+" menu's MCP servers picker opens INLINE
        // in the card, above the tools (the host rule: a dialog's pickers
        // open in its flow and the window follows its content, EXP-1155),
        // instead of a popover the dialog would clip.
        let strip = match (strip, self.inline_picker(cx)) {
            (strip, None) => strip,
            (strip, Some(picker)) => Some(
                v_flex().w_full().min_w_0().gap_1().children(strip).child(picker).into_any_element(),
            ),
        };
        // #EXP-2696: the Issue tab adds its TITLE above the ONE text field.
        let title = issue_tab.then(|| self.render_title());
        // #EXP-2696 (plan v4): the Selects stand in a row UNDER the box.
        let values = self.render_bottom_values(cx);
        let tab_value = self.selected_tab(cx).map(|tab| tab.value).unwrap_or_default();
        let bottom = crate::new_composer::bottom_row("chat", &tab_value, values);
        // #EXP-2841: expanded, the text takes the dialog's room: the box
        // fills the height between the top row and the row under it, the
        // field fills the box and scrolls inside itself.
        let fill = self.fills_dialog();
        self.mention.update(cx, |mention, cx| mention.set_fill(fill, cx));
        let composer = crate::composer::GlassComposer::new(
            v_flex()
                .id(SharedString::from(domain::new_composer::NEW_COMPOSER.test_ids.field.clone()))
                .w_full()
                .min_w_0()
                .gap_1()
                .px_1()
                .when(fill, |this| this.flex_1().min_h_0())
                .children(title)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .when(fill, |this| this.flex_1().min_h_0())
                        // The captures run before the field's own handlers: with the
                        // `/` menu open the keys drive it, never the send.
                        .capture_action(cx.listener(Self::on_slash_up))
                        .capture_action(cx.listener(Self::on_slash_down))
                        .capture_action(cx.listener(Self::on_slash_escape))
                        .capture_action(cx.listener(Self::on_slash_enter))
                        .capture_action(cx.listener(Self::on_slash_tab))
                        .child(self.mention.clone()),
                )
                .into_any_element(),
        )
        .strip(strip)
        // #EXP-2696: THE BOX: the text, then `+` and the action bottom right.
        .cluster_end()
        // EXP-1249: the ONE tool — the "+" menu (the `ui-add` plus ×4).
        .tool(self.plus_tool(window, cx))
        .row_host("chat-controls")
        .submit(submit)
        // #EXP-1841: a drop stages like a pick or a paste; #EXP-2253: the
        // card paints the drop look while files hover it.
        .on_files(cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| {
            this.stage_images(composer_images::dropped_files(paths), window, cx)
        }));
        // #EXP-2696: no headline ('Implement …'): a subject's chips lead
        // the card instead.
        let headline = self.render_headline(cx);
        let composer = match headline {
            Some(chips) => composer.leading(chips),
            None => composer,
        };
        // EXP-1271: while a start is on its way the options line is the
        // STARTING row: the mark, "Starting on <device>", the elapsed time.
        // NEW-3: an agent subject HIDES the options line (Device · Account ·
        // Model · Plan · Repository): the DM runs on the agent's own device
        // and login.
        // S-3: NO options line under the card (Device, Account, Model and
        // Repository are "+" rows now): only the STARTING row while a start
        // is out.
        let options = match &self.starting {
            Some(starting) => Some(div()
                .w_full()
                .min_w_0()
                .px_1()
                .child(crate::feedback::starting_row(
                    crate::feedback::TEST_ID_STARTING,
                    &starting.device,
                    starting.since,
                    crate::surface::page_ground(),
                    cx,
                ))
                .into_any_element()),
            None => None,
        };
        let muted = cx.theme().muted_foreground;
        let mut notes = v_flex().w_full().min_w_0().gap_0p5().px_1().text_xs();
        if let Some(notice) = &self.notice {
            notes = notes.child(div().text_color(muted).child(notice.clone()));
        }
        // EXP-836: the ▶ named a machine this run cannot go to. It is a WARNING,
        // not a blocker — the fallback machine takes the run (web parity).
        if let Some(note) = request_note {
            notes = notes.child(div().text_color(cx.theme().warning).child(note));
        }
        // EXP-862: the blocker still disables the send — only the NOTE is
        // filtered, and the one it drops is the empty composer telling the
        // reader to type into the composer they are looking at.
        let blocker_note = blocker
            .filter(|_| !self.sending)
            .filter(|reason| chat_launch::note_for_blocker(Some(reason.as_ref())).is_some());
        let blocker_note = blocker_note.filter(|reason| Some(reason) != readiness_summary.as_ref() && Some(reason) != target_notice.as_ref());
        if let Some(note) = target_notice {
            notes = notes.child(div().text_color(cx.theme().warning).child(note));
        }
        if let Some((row, target)) = readiness {
            // #EXP-1770: the shared readiness document, its row alone.
            let props = Self::readiness_row_props(target, cx);
            self.readiness_row.update(cx, |block, cx| block.show(crate::settings::readiness::Shape::Single(&row), props, cx));
            notes = notes.child(self.readiness_row.clone());
        }
        if let Some(reason) = blocker_note {
            // EXP-862: the blocker is a sentence and nothing else — the
            // "Sign in to <agent>" pill it used to carry is gone ×4; a login
            // is offered ONCE, on the account chip that owns it (Devices).
            notes = if reason.as_ref() == chat_launch::ACTIONS_LOADING {
                notes.child(crate::feedback::inline_status(crate::feedback::WORD_LOADING, true, cx))
            } else {
                notes.child(div().w_full().min_w_0().text_color(muted).child(reason))
            };
        }
        if let Some(note) = no_session_note {
            notes = notes.child(div().text_color(muted).child(note));
        }
        // #EXP-2696 (new-composer.json): THE TOP ROW over the card; no
        // 'Start a session' title, no agent row, no context row under it.
        let top = self.render_top_row(window, cx);
        v_flex()
            .id(SharedString::from(domain::new_composer::NEW_COMPOSER.test_ids.root.clone()))
            .w_full()
            .min_w_0()
            .gap_2()
            .when(fill, |this| this.size_full().min_h_0())
            .child(top)
            .child(
                v_flex()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .when(fill, |this| this.flex_1().min_h_0())
                    .child(
                        crate::composer::glass_composer(composer)
                            .when(fill, |this| this.flex_1().min_h_0())
                            .capture_action(cx.listener(Self::on_paste)),
                    )
                    .children(slash),
            )
            .child(bottom)
            .children(options)
            .child(notes)
            .into_any_element()
    }

    /// HOME (`Screen::Home`, FEED-100): the DAWN over the launcher, nothing
    /// under its options line but Getting started while the team has no
    /// board, centred in the page's one scroll. The composer IS the page, so
    /// it sits in the middle of it (web `justify-center`).
    fn render_page(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let launcher = self.render_launcher(window, cx);
        // EXP-1270: a team with no board yet gets the Getting started block
        // under the composer (its first step creates the board).
        let getting_started = self
            .team_id
            .clone()
            .filter(|team_id| {
                Store::global(cx)
                    .collections()
                    .boards_in_team(team_id, cx)
                    .is_empty()
            })
            .and_then(|team_id| crate::getting_started::inline_list(&team_id, cx));
        // The stack must NOT shrink: inside the scroll column a
        // flex-shrinkable child gets squeezed to the viewport and its
        // trailing rows (options, the blocker note) clipped.
        let column = v_flex()
            .id(home_greeting::TEST_ID_HOME)
            .w_full()
            .max_w(px(PROMPT_MAX_W))
            .min_w_0()
            .flex_shrink_0()
            .child(launcher)
            .children(getting_started.map(|block| {
                div()
                    .w_full()
                    .pt(px(home_greeting::COMPOSER_TO_GETTING_STARTED_PX))
                    .child(block)
            }));
        v_flex()
            .size_full()
            .min_h_0()
            .track_focus(&self.focus_handle)
            .child(crate::scroll_pane::v_scroll_pane(
                "chat-page-scroll",
                &self.page_scroll,
                v_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .p_6()
                    .gap_6()
                    .min_h_full()
                    .justify_center()
                    // EXP-1314: the dawn stands ON the card (its fade ends
                    // at the card's top edge), so no gap between the two.
                    .child(v_flex().w_full().items_center().child(dawn(cx)).child(column))
                    // #EXP-1860: clear of the Assistant FAB (web `PAGE_END_CLEARANCE`).
                    .child(crate::assistant_fab::page_end(window, cx)),
            ))
            .into_any_element()
    }

    /// EXP-1037 — the composer in its DIALOG window: the launcher alone, in
    /// the window's own scroll. No page chrome — a dialog always has a
    /// subject, and the one thing left to decide is whether to send it.
    fn render_dialog(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let body = self.render_launcher(window, cx);
        // #EXP-2841: expanded = no scroll around the launcher: it fills the
        // panel (the web DialogContent's `p-3`), the text box takes the room
        // and scrolls inside itself, the row under it stays at the bottom.
        if self.fills_dialog() {
            return v_flex()
                .size_full()
                .min_h_0()
                .p_3()
                .track_focus(&self.focus_handle)
                .child(body)
                .into_any_element();
        }
        self.fit_dialog(window, cx);
        // EXP-1155: the content reports at prepaint; a change repaints once so
        // the fit above reads this frame's height (steady state: no notify).
        let view_id = cx.entity_id();
        let content_slot = self.dialog_fit.as_ref().map(|fit| fit.content_h.clone()).unwrap_or_default();
        v_flex()
            .size_full()
            .min_h_0()
            .track_focus(&self.focus_handle)
            .child(
                crate::scroll_pane::v_scroll_pane(
                    "chat-dialog-scroll",
                    &self.page_scroll,
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        // #EXP-2841: the web DialogContent's `p-3` around
                        // the tabs and the box.
                        .p_3()
                        .on_prepaint(move |bounds, _, cx| {
                            if content_slot.get() != bounds.size.height {
                                content_slot.set(bounds.size.height);
                                cx.notify(view_id);
                            }
                        })
                        .child(body),
                ),
            )
            .into_any_element()
    }

    /// EXP-1155: size the dialog to the launcher: its measured content, capped
    /// at [`DialogFit::max_height`] ([`dialog_fit_height`]). The resize is
    /// top-anchored, so the dialog grows downward.
    fn fit_dialog(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        // #EXP-2696: an expanded composer holds its size.
        if self.expanded {
            return;
        }
        let Some(fit) = self.dialog_fit.as_ref() else {
            return;
        };
        // EXP-1557: the in-window dialog's content box, not the window.
        let Some(current) = crate::native_dialog::dialog_size(window, cx) else {
            return;
        };
        if let Some(height) = dialog_fit_height(fit.content_h.get(), fit.max_height, current.height) {
            crate::native_dialog::resize_dialog_keeping_top(window, cx, gpui::size(current.width, height));
        }
    }
}

/// FEED-100 — the DAWN: the faint brand mark's TOP HALF above the card, the
/// page only (never the dialog), with no hitbox so it never takes a click.
/// The half FADES out toward the card (solid for its top third, transparent
/// at the clip's bottom edge): gpui paints no alpha mask, so the clip is
/// [`PAGE_MARK_FADE_STEPS`] horizontal slices, each the icon offset up by
/// its row and inked a step fainter (web's `mask-image: linear-gradient(
/// black 33%, transparent)`).
pub(crate) fn dawn(cx: &App) -> AnyElement {
    let slice_h = PAGE_MARK_SIZE * PAGE_MARK_SHOWN / PAGE_MARK_FADE_STEPS as f32;
    let foreground = cx.theme().foreground;
    v_flex()
        .id(home_greeting::TEST_ID_MARK)
        .w(px(PAGE_MARK_SIZE))
        .max_w_full()
        .flex_shrink_0()
        .overflow_hidden()
        .children((0..PAGE_MARK_FADE_STEPS).map(|row| {
            let top = (row as f32 + 0.5) / PAGE_MARK_FADE_STEPS as f32;
            let fade = ((1. - top) / (1. - 0.33)).clamp(0., 1.);
            div()
                .w_full()
                .h(px(slice_h))
                .flex_shrink_0()
                .overflow_hidden()
                .flex()
                .justify_center()
                .items_start()
                .child({
                    // #LOGS-5: the logo `Icon`'s box, its tile rasterized off the main thread.
                    let color = foreground.opacity(PAGE_MARK_ALPHA * fade);
                    gpui::canvas(
                        |_, _, _| (),
                        move |bounds, (), window, cx| {
                            crate::dawn_mark::paint(bounds, color, PAGE_MARK_SHOWN, window, cx)
                        },
                    )
                    .size(px(PAGE_MARK_SIZE))
                    .flex_shrink_0()
                    .mt(px(-(row as f32) * slice_h))
                })
        }))
        .into_any_element()
}

/// EXP-1037 — the composer that is currently open in a dialog window. WEAK:
/// the dialog window owns the view, and a closed dialog must not keep it
/// alive; a stale handle simply stops answering.
struct OpenComposerDialog(gpui::WeakEntity<ChatScreenView>);

impl gpui::Global for OpenComposerDialog {}

/// EXP-1249 — one row of the "+" menu, in `fixtures/composer-menu.json`
/// `rows` order ([`composer_menu_rows`] decides which render). S-3: the
/// runner submenus (Model, Repository) are rows; the `message-agent` row
/// is gone (the agent row above the card picks). #EXP-2668: a NEW chat's
/// Device and Account live in the context row
/// ([`crate::composer_context_row`]); owner 2026-12-15 (#EXP-2782): a
/// RUNNING chat's are these rows again (`session` / `agent` only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ComposerMenuRow {
    AddFile,
    ImplementIssue,
    Prompts,
    Separator,
    Device,
    Account,
    Model,
    Repository,
    /// #EXP-2772: a new session's design system, right after Repository.
    DesignSystem,
    Effort,
    McpServers,
    /// #EXP-1660 (skills.json `menuRow`): right after MCP servers.
    Skills,
    ComputerUse,
}

impl ComposerMenuRow {
    /// The row's CONCEPT icon (the fixture's `icon`); a separator has none.
    pub(crate) fn icon(self) -> Option<crate::icons::ExpIcon> {
        Some(match self {
            Self::AddFile => registry::UI_ATTACH,
            Self::ImplementIssue => registry::EDITOR_ISSUE_REF,
            Self::Prompts => registry::CODING_COMMAND,
            Self::Separator => return None,
            Self::Device => registry::NAV_DEVICES,
            Self::Account => registry::SETTINGS_ACCOUNT,
            Self::Model => registry::CODING_ASSISTANT,
            Self::Repository => registry::SETTINGS_REPOSITORIES,
            Self::DesignSystem => registry::SETTINGS_DESIGN_SYSTEMS,
            Self::Effort => registry::UI_ESTIMATE,
            Self::McpServers => registry::UI_MCP,
            Self::Skills => registry::UI_DOCS,
            Self::ComputerUse => registry::NAV_COMPUTER,
        })
    }

    pub(crate) fn menu_icon(self) -> Icon {
        Icon::new(self.icon().unwrap_or(registry::UI_ADD))
    }

    /// The fixture's `label` (Effort: the claude word; codex reads
    /// `codexLabel`, [`coding::CodingAgent::effort_label`]).
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::AddFile => MENU_ADD_FILE,
            Self::ImplementIssue => MENU_IMPLEMENT_ISSUE,
            Self::Prompts => MENU_PROMPTS,
            Self::Separator => "",
            Self::Device => MENU_DEVICE,
            Self::Account => MENU_ACCOUNT,
            Self::Model => MENU_MODEL,
            Self::Repository => MENU_REPOSITORY,
            Self::DesignSystem => MENU_DESIGN_SYSTEM,
            Self::Effort => "Effort",
            Self::McpServers => MENU_MCP_SERVERS,
            Self::Skills => domain::skills::MENU_LABEL,
            Self::ComputerUse => MENU_COMPUTER_USE,
        }
    }

    /// The fixture's `surfaces`.
    fn surfaces(self) -> &'static [ComposerSurface] {
        use ComposerSurface::*;
        match self {
            Self::AddFile
            | Self::ImplementIssue
            | Self::Prompts
            | Self::Separator
            | Self::Model => {
                &[Launch, Session, Agent]
            }
            // #EXP-2782: a running chat's (a new chat's sit under the box).
            Self::Device | Self::Account => &[Session, Agent],
            // #EXP-1793: an agent chat picks its conversation's servers too.
            // #FEED-316: and its turn's Computer use.
            Self::McpServers | Self::ComputerUse => &[Launch, Agent],
            _ => &[Launch],
        }
    }

    /// The fixture's `when` (all must hold).
    fn when(self, c: &ComposerMenuConditions) -> bool {
        match self {
            Self::AddFile | Self::ImplementIssue | Self::Separator => true,
            Self::Prompts => c.prompts,
            Self::Device => c.device,
            Self::Account => c.account,
            Self::Model => c.model,
            Self::Repository => c.temporary && c.repositories,
            Self::DesignSystem => c.temporary && c.design_systems,
            Self::Effort => c.temporary,
            Self::McpServers => c.mcp_pick && c.mcp,
            Self::Skills => c.temporary && c.skills,
            Self::ComputerUse => c.computer_use_pick && c.computer_use,
        }
    }
}

/// S-3: which composer the "+" sits on (a row's `surfaces`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ComposerSurface {
    Launch,
    Session,
    Agent,
}

/// The fixture's `conditions`: which `when` rows hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ComposerMenuConditions {
    /// Launch: the agent row picks Temporary session.
    pub(crate) temporary: bool,
    /// #EXP-2782: a running chat's device can change here (the session
    /// device move, an app editor's pick).
    pub(crate) device: bool,
    /// #EXP-2782: a running chat's login can change here (the session
    /// account switch, an app editor's pick).
    pub(crate) account: bool,
    pub(crate) model: bool,
    /// The team has more than one repository.
    pub(crate) repositories: bool,
    pub(crate) mcp: bool,
    /// #EXP-1793: the MCP servers pick can change here: launch while
    /// temporary; an agent chat, always.
    pub(crate) mcp_pick: bool,
    /// #EXP-1660: the team has at least one skill.
    pub(crate) skills: bool,
    pub(crate) computer_use: bool,
    /// #FEED-316: the computer use pick can change here: launch while
    /// temporary (the run's) or with an agent picked (that message's
    /// turn); an agent chat, always; never a session's composer.
    pub(crate) computer_use_pick: bool,
    /// #EXP-1434: the team has at least one prompt.
    pub(crate) prompts: bool,
    /// #EXP-2772: the team has a PUBLISHED design system and the agent runs
    /// coding work (never a phone's `local`).
    pub(crate) design_systems: bool,
}

impl ComposerMenuConditions {
    /// The LAUNCH composer's conditions off the cluster's menu state, the
    /// agent row's pick (#FEED-316: `agent_computer_use` = a picked agent's
    /// toggle while its device offers it) and the team's repositories.
    pub(crate) fn launch(
        options: &launch_options::ComposerMenu,
        temporary: bool,
        agent_computer_use: Option<bool>,
        repositories: usize,
        prompts: bool,
        design_systems: bool,
    ) -> Self {
        // #EXP-2746 (composer-menu.json `repositories`, phone-runner.json): a
        // phone's `local` agent has no login, repository, MCP or skills pick.
        let local = options.local;
        Self {
            temporary,
            // #EXP-2782: a new chat picks them under the box.
            device: false,
            account: false,
            model: temporary,
            repositories: repositories > 1 && !local,
            mcp: !options.mcp_servers.is_empty(),
            mcp_pick: temporary && !local,
            skills: options.skills_count > 0,
            computer_use: if temporary { options.computer_use.is_some() } else { agent_computer_use.is_some() },
            // The launch is either a Temporary session or a message to an agent.
            computer_use_pick: true,
            prompts,
            design_systems: design_systems && !local,
        }
    }
}

/// EXP-1249 — the "+" menu's rows (fixtures/composer-menu.json, ×4) on
/// `surface`: a row only where it exists and while its `when` holds, then
/// the separators TIDIED (never leading, trailing or doubled). Pure.
pub(crate) fn composer_menu_rows(surface: ComposerSurface, conditions: ComposerMenuConditions) -> Vec<ComposerMenuRow> {
    use ComposerMenuRow::*;
    const ALL: [ComposerMenuRow; 16] = [
        AddFile,
        ImplementIssue,
        Prompts,
        Separator,
        Device,
        Account,
        Model,
        Repository,
        DesignSystem,
        Separator,
        Effort,
        Separator,
        McpServers,
        Skills,
        ComputerUse,
        Separator,
    ];
    tidy_separators(ALL.into_iter().filter(|row| row.surfaces().contains(&surface) && row.when(&conditions)))
}

/// #EXP-2772 (DEV-ONLY, `EXP_DEV_COMPOSER_MENU=design`): how many Downs
/// light the launch "+"'s Design row (0 = no such row: the root).
fn dev_design_steps(
    options: Option<&launch_options::ComposerMenu>,
    runner: &RunnerMenu,
    temporary: bool,
    agent_computer_use: Option<bool>,
) -> usize {
    let Some(options) = options else { return 0 };
    let conditions = ComposerMenuConditions::launch(
        options,
        temporary,
        agent_computer_use,
        runner.repos.len(),
        !runner.prompts.is_empty(),
        runner.design.as_ref().is_some_and(|design| design.visible),
    );
    launch_menu_rows(conditions, Some(options))
        .into_iter()
        .filter(|row| *row != ComposerMenuRow::Separator)
        .position(|row| row == ComposerMenuRow::DesignSystem)
        .map_or(0, |at| at + 1)
}

/// The fixture's separator rule: never leading, trailing or doubled.
fn tidy_separators(rows: impl IntoIterator<Item = ComposerMenuRow>) -> Vec<ComposerMenuRow> {
    use ComposerMenuRow::Separator;
    let mut tidy: Vec<ComposerMenuRow> = Vec::new();
    for row in rows {
        if row == Separator && tidy.last().is_none_or(|last| *last == Separator) {
            continue;
        }
        tidy.push(row);
    }
    if tidy.last() == Some(&Separator) {
        tidy.pop();
    }
    tidy
}

/// The LAUNCH "+" menu's rows off the cluster's state: [`composer_menu_rows`]
/// minus a row that binds to nothing (#EXP-2746: Effort for an agent
/// without efforts, a phone's `local`), its separators dropped with it.
pub(crate) fn launch_menu_rows(
    conditions: ComposerMenuConditions,
    options: Option<&launch_options::ComposerMenu>,
) -> Vec<ComposerMenuRow> {
    let rows = composer_menu_rows(ComposerSurface::Launch, conditions);
    if options.is_some_and(|options| options.effort_choices.is_empty()) {
        return tidy_separators(rows.into_iter().filter(|row| *row != ComposerMenuRow::Effort));
    }
    rows
}

/// S-3: the launch composer's runner submenus' state (Device, Account,
/// Model, Repository), read off the host view in ONE pass for the menu.
#[derive(Clone, Default)]
pub(crate) struct RunnerMenu {
    /// `(device_id, label, sandbox badge, line)` candidates (#EXP-2473: the
    /// line = a cloud device's state badge label); the picked id.
    pub(crate) devices: Vec<(String, String, Option<domain::device_sandbox::SandboxBadge>, Option<String>)>,
    pub(crate) device_picked: Option<String>,
    pub(crate) accounts: Vec<coding::AccountOption>,
    pub(crate) account_picked: String,
    pub(crate) models: &'static [(&'static str, &'static str)],
    /// #EXP-2746: a phone's Model rows (non-empty = they replace
    /// [`Self::models`]): every `localModel` by its label, the ones the
    /// phone does not hold disabled.
    pub(crate) local_models: Vec<domain::phone_runner::LocalModelChoice>,
    pub(crate) model_picked: String,
    pub(crate) repos: Vec<ActionRepoRow>,
    pub(crate) repo_picked: Option<String>,
    /// #EXP-1434: the team's prompts (the `/` menu's, in its order).
    pub(crate) prompts: Vec<crate::slash_commands::SlashPrompt>,
    /// #EXP-2772 (design-systems.json `composerPick`): the Design row.
    pub(crate) design: Option<domain::design_systems::ComposerPick>,
}

impl RunnerMenu {
    /// #EXP-1752: a key over what the runner submenus draw (the device
    /// candidates and pick, the logins, models and repositories): the open
    /// "+" menu rebuilds when it changes ([`crate::controls::PointerMenu::live`]),
    /// so machines landing seconds after the open show up in it.
    pub(crate) fn content_key(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.devices.hash(&mut hasher);
        self.device_picked.hash(&mut hasher);
        for option in &self.accounts {
            option.account_option_key().hash(&mut hasher);
            option.email.hash(&mut hasher);
        }
        self.account_picked.hash(&mut hasher);
        self.models.hash(&mut hasher);
        self.local_models.hash(&mut hasher);
        self.model_picked.hash(&mut hasher);
        for repo in &self.repos {
            repo.id.hash(&mut hasher);
        }
        self.repo_picked.hash(&mut hasher);
        if let Some(design) = &self.design {
            design.value.hash(&mut hasher);
            for option in &design.options {
                option.value.hash(&mut hasher);
                option.label.hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    fn model_value(&self) -> Option<String> {
        if !self.local_models.is_empty() {
            return self.local_models.iter().find(|model| model.id == self.model_picked).map(|model| model.label.clone());
        }
        self.models
            .iter()
            .find(|(_, value)| *value == self.model_picked)
            .map(|(label, _)| (*label).to_string())
    }

    /// #EXP-2782: the picked login's email (the Account › row's value).
    pub(crate) fn account_value(&self) -> Option<String> {
        self.accounts
            .iter()
            .find(|option| option.account_option_key() == self.account_picked)
            .or_else(|| self.accounts.first())
            .map(|option| option.email.clone())
    }

    /// S-3: THE account picker's rows as the "+" Account › submenu (every
    /// login the target machine reports, across agents; the EXP-992 usage
    /// preview on hover), the pick checked. #EXP-1729: an app editor's
    /// composer draws the same rows. #EXP-2782: restored as before #106.
    pub(crate) fn account_row(
        &self,
        menu: gpui_component::menu::PopupMenu,
        test_id: &'static str,
        on_pick: Rc<dyn Fn(coding::AccountOption, &mut Window, &mut App)>,
        window: &mut Window,
        cx: &mut gpui::Context<gpui_component::menu::PopupMenu>,
    ) -> gpui_component::menu::PopupMenu {
        let row = ComposerMenuRow::Account;
        let accounts = self.accounts.clone();
        let picked = self.account_picked.clone();
        menu.submenu_with_value(Some(row.menu_icon()), row.label(), self.account_value(), window, cx, move |mut sub, _, _| {
            for option in &accounts {
                let checked = option.account_option_key() == picked;
                let agent = option.agent;
                let label = SharedString::from(option.email.clone());
                let picked_option = option.clone();
                let on_pick = on_pick.clone();
                sub = sub.item(crate::controls::pointer_account_item(
                    format!("{test_id}-{}", option.account_option_key()),
                    move || crate::coding_selects::agent_mark(agent),
                    label,
                    option.health.badge_label(),
                    checked,
                    option.limits.clone(),
                    move |window, cx| on_pick(picked_option.clone(), window, cx),
                ));
            }
            sub
        })
    }

    /// S-3: THE model list of the picked agent as the "+" Model › submenu.
    pub(crate) fn model_row(
        &self,
        menu: gpui_component::menu::PopupMenu,
        on_pick: Rc<dyn Fn(String, &mut Window, &mut App)>,
        window: &mut Window,
        cx: &mut gpui::Context<gpui_component::menu::PopupMenu>,
    ) -> gpui_component::menu::PopupMenu {
        let row = ComposerMenuRow::Model;
        let runner = self.clone();
        menu.submenu_with_value(Some(row.menu_icon()), row.label(), self.model_value(), window, cx, move |sub, _, _| {
            runner.model_items(sub, on_pick.clone())
        })
    }

    /// The Model submenu's rows: the picked agent's models, the pick
    /// checked. #EXP-2746: a phone's models instead, one it does not hold
    /// disabled.
    pub(crate) fn model_items(
        &self,
        mut sub: gpui_component::menu::PopupMenu,
        on_pick: Rc<dyn Fn(String, &mut Window, &mut App)>,
    ) -> gpui_component::menu::PopupMenu {
        let picked = self.model_picked.clone();
        if !self.local_models.is_empty() {
            for model in &self.local_models {
                let value = model.id.clone();
                let on_pick = on_pick.clone();
                sub = sub.item(
                    crate::controls::pointer_check_item(model.label.clone(), picked == value, move |window, cx| {
                        on_pick(value.clone(), window, cx)
                    })
                    .disabled(model.disabled),
                );
            }
            return sub;
        }
        for (label, value) in self.models {
            let value = (*value).to_string();
            let on_pick = on_pick.clone();
            sub = sub.item(crate::controls::pointer_check_item(*label, picked == value, move |window, cx| {
                on_pick(value.clone(), window, cx)
            }));
        }
        sub
    }

    fn repo_value(&self) -> Option<String> {
        self.repo_picked
            .as_deref()
            .and_then(|id| self.repos.iter().find(|repo| repo.id == id))
            .or_else(|| self.repos.first())
            .map(|repo| repo.full_name.clone())
    }
}

/// EXP-1249 — the LAUNCH composer's "+" menu (web `launch-composer.tsx`'s
/// menu, the styleguide `menu` entry's composer specimen), row by row off
/// [`composer_menu_rows`] on the launch surface. `options` is `None` until
/// the launch cluster exists (then only the first group shows). S-3:
/// `temporary` = the agent row picks Temporary session (an agent picked
/// hides the runner and work rows); `runner` feeds the Device / Account /
/// Model / Repository submenus (THE pickers' rows, the pick checked).
#[allow(clippy::too_many_arguments)]
pub(crate) fn plus_menu(
    mut menu: gpui_component::menu::PopupMenu,
    view: &gpui::WeakEntity<ChatScreenView>,
    options: Option<&launch_options::ComposerMenu>,
    runner: &RunnerMenu,
    temporary: bool,
    agent_computer_use: Option<bool>,
    window: &mut Window,
    cx: &mut gpui::Context<gpui_component::menu::PopupMenu>,
) -> gpui_component::menu::PopupMenu {
    use crate::controls::{
        menu_row_value, pointer_check_item, pointer_menu_item, pointer_toggle_item,
    };
    let open = |picker: ComposerPicker| {
        let view = view.clone();
        move |_: &mut Window, cx: &mut App| {
            if let Some(view) = view.upgrade() {
                view.update(cx, |this, cx| this.open_composer_picker(picker, cx));
            }
        }
    };
    let root = cx.entity().downgrade();
    menu = search_list::search_submenu_parent(menu.min_w(px(260.)));
    let conditions = match options {
        Some(options) => {
            ComposerMenuConditions::launch(
                options,
                temporary,
                agent_computer_use,
                runner.repos.len(),
                !runner.prompts.is_empty(),
                runner.design.as_ref().is_some_and(|design| design.visible),
            )
        }
        None => ComposerMenuConditions { prompts: !runner.prompts.is_empty(), ..ComposerMenuConditions::default() },
    };
    let rows = launch_menu_rows(conditions, options);
    for row in rows {
        menu = match (row, options) {
            (ComposerMenuRow::Separator, _) => menu.separator(),
            // SLOP-28 (EXP-1259 D5): THE search list as a submenu — hover
            // or Right opens it, Left/Escape hand the keys back.
            (ComposerMenuRow::ImplementIssue, _) => {
                let view = view.clone();
                let root = root.clone();
                menu.submenu_with_icon(
                    Some(row.menu_icon()),
                    MENU_IMPLEMENT_ISSUE,
                    window,
                    cx,
                    move |sub, window, cx| {
                        search_list::menu_search_list_submenu(
                            "chat-implement-issue",
                            implement_issue_source(&view),
                            sub,
                            root.clone(),
                            window,
                            cx,
                        )
                    },
                )
            }
            // #EXP-1434: THE search list over the team's prompts; a pick =
            // the `/` menu's pick here (the prompt becomes the subject).
            (ComposerMenuRow::Prompts, _) => {
                let view = view.clone();
                let root = root.clone();
                let prompts = runner.prompts.clone();
                menu.submenu_with_icon(Some(row.menu_icon()), MENU_PROMPTS, window, cx, move |sub, window, cx| {
                    let view = view.clone();
                    let pick: Rc<dyn Fn(crate::slash_commands::SlashPrompt, &mut Window, &mut App)> =
                        Rc::new(move |prompt, window, cx| {
                            if let Some(view) = view.upgrade() {
                                view.update(cx, |this, cx| this.pick_menu_prompt(prompt, window, cx));
                            }
                        });
                    search_list::menu_search_list_submenu(
                        "chat-prompts",
                        search_list::prompt_source(prompts.clone(), pick),
                        sub,
                        root.clone(),
                        window,
                        cx,
                    )
                })
            }
            (ComposerMenuRow::AddFile, _) => menu.item({
                let view = view.clone();
                pointer_menu_item(None, MENU_ADD_FILE, |_| None, move |window, cx| {
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |_, cx| {
                            composer_images::pick_attachment_files(window, cx, |this, read, window, cx| {
                                this.stage_images(read, window, cx)
                            });
                        });
                    }
                })
                .icon(row.menu_icon())
            }),
            // S-3: THE model list of the picked agent.
            (ComposerMenuRow::Model, _) => {
                let view = view.clone();
                runner.model_row(
                    menu,
                    Rc::new(move |value, window, cx| {
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |this, cx| {
                                ChatScreenView::launch_access(this).pick_model(&value, window, cx);
                                cx.notify();
                            });
                        }
                    }),
                    window,
                    cx,
                )
            }
            // S-3: THE repository rows (only while the team has > 1).
            (ComposerMenuRow::Repository, _) => {
                let repos = runner.repos.clone();
                let picked = runner.repo_picked.clone().or_else(|| repos.first().map(|repo| repo.id.clone()));
                let view = view.clone();
                menu.submenu_with_value(
                    Some(row.menu_icon()),
                    row.label(),
                    runner.repo_value(),
                    window,
                    cx,
                    move |mut sub, _, _| {
                        for repo in &repos {
                            let view = view.clone();
                            let checked = picked.as_deref() == Some(repo.id.as_str());
                            let repo = repo.clone();
                            sub = sub.item(pointer_check_item(repo.full_name.clone(), checked, move |_, cx| {
                                let repo = repo.clone();
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |this, cx| {
                                        this.repo_picked = Some(repo.id.clone());
                                        this.chat_repo = Some(repo);
                                        cx.notify();
                                    });
                                }
                            }));
                        }
                        sub
                    },
                )
            }
            // #EXP-2772 (design-systems.json `composerPick`): THE single
            // picker rows (published systems by name, then None), the pick
            // checked; the row's value = the picked label.
            (ComposerMenuRow::DesignSystem, _) => {
                let Some(design) = runner.design.clone() else {
                    continue;
                };
                let view = view.clone();
                menu.submenu_with_value(
                    Some(row.menu_icon()),
                    row.label(),
                    Some(SharedString::from(design.label.clone())),
                    window,
                    cx,
                    move |mut sub, _, _| {
                        for option in &design.options {
                            let view = view.clone();
                            let value = option.value.clone();
                            sub = sub.item(pointer_check_item(option.label.clone(), design.value == option.value, move |_, cx| {
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |this, cx| {
                                        this.pick_design_system(value.clone());
                                        cx.notify();
                                    });
                                }
                            }));
                        }
                        sub
                    },
                )
            }
            // #FEED-316: a message to an agent: THE same toggle, the turn's pick.
            (ComposerMenuRow::ComputerUse, _) if !temporary => {
                let Some(on) = agent_computer_use else {
                    continue;
                };
                let view = view.clone();
                menu.item(
                    pointer_toggle_item("chat-menu-computer-use", None, MENU_COMPUTER_USE, on, move |on, _, cx| {
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |this, cx| {
                                this.set_agent_computer_use(on, cx);
                                cx.notify();
                            });
                        }
                    })
                    .icon(row.menu_icon())
                    // #FEED-345: a switch row flips and the menu stays open.
                    .keep_open(true),
                )
            }
            // #EXP-2782: never on launch (the context row picks them).
            (ComposerMenuRow::Device | ComposerMenuRow::Account, _) => menu,
            (_, None) => menu,
            (ComposerMenuRow::Effort, Some(options)) => {
                let effort_label = SharedString::from(options.effort_label);
                let effort_value = SharedString::from(options.effort_value());
                let choices = options.effort_choices;
                let picked = options.effort_picked.clone();
                let view = view.clone();
                menu.submenu_with_value(
                    Some(row.menu_icon()),
                    effort_label,
                    Some(effort_value),
                    window,
                    cx,
                    move |mut sub, _, _| {
                        for (label, value) in choices {
                            let view = view.clone();
                            let value = (*value).to_string();
                            sub = sub.item(pointer_check_item(*label, picked == value, move |window, cx| {
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |this, cx| {
                                        ChatScreenView::launch_access(this).pick_effort(&value, window, cx);
                                        cx.notify();
                                    });
                                }
                            }));
                        }
                        sub
                    },
                )
            }
            (ComposerMenuRow::McpServers, Some(options)) => {
                // The fixture: the row shows the number picked, no value at zero.
                let value = options.mcp_value().map(SharedString::from);
                menu.item(
                    pointer_menu_item(
                        None,
                        MENU_MCP_SERVERS,
                        move |cx| Some(menu_row_value(value.clone(), true, cx)),
                        open(ComposerPicker::McpServers),
                    )
                    .icon(row.menu_icon()),
                )
            }
            (ComposerMenuRow::Skills, Some(options)) => {
                // skills.json `menuValueCases`: the number picked, none at zero.
                let value = options.skills_value().map(SharedString::from);
                menu.item(
                    pointer_menu_item(
                        None,
                        domain::skills::MENU_LABEL,
                        move |cx| Some(menu_row_value(value.clone(), true, cx)),
                        open(ComposerPicker::Skills),
                    )
                    .icon(row.menu_icon()),
                )
            }
            (ComposerMenuRow::ComputerUse, Some(options)) => {
                let Some(on) = options.computer_use else {
                    continue;
                };
                let view = view.clone();
                menu.item(
                    pointer_toggle_item(
                        "chat-menu-computer-use",
                        None,
                        MENU_COMPUTER_USE,
                        on,
                        move |on, _, cx| {
                            if let Some(view) = view.upgrade() {
                                view.update(cx, |this, cx| {
                                    ChatScreenView::launch_access(this).set_computer_use(on);
                                    cx.notify();
                                });
                            }
                        },
                    )
                    .icon(row.menu_icon())
                    // #FEED-345: a switch row flips and the menu stays open.
                    .keep_open(true),
                )
            }
        };
    }
    menu
}

/// SLOP-28 — "+" → Implement issue ›: the issue rows (status glyph, mono
/// identifier, title), the picks pinned first with their check, the repo
/// probe's note on the rest; a pick toggles and keeps the menu open, the
/// footer's Implement button closes it (the picks already are the subject).
fn implement_issue_source(view: &gpui::WeakEntity<ChatScreenView>) -> search_list::MenuListSource {
    let rows_view = view.clone();
    let pick_view = view.clone();
    let empty_view = view.clone();
    let footer_view = view.clone();
    search_list::MenuListSource {
        placeholder: search_list::ISSUE_SEARCH_PLACEHOLDER,
        rows: Rc::new(move |query: &str, _window: &mut Window, cx: &mut App| {
            let Some(view) = rows_view.upgrade() else {
                return Vec::new();
            };
            let this = view.read(cx);
            let (rows, checked, notes) = this.implement_pool(cx);
            let (order, _, _) = this.issue_pick_memo.borrow_mut().get(&rows, &checked, query);
            let at_cap = checked.len() >= issue_picker::MAX_ISSUES_PER_RUN;
            order
                .into_iter()
                .filter_map(|ix| rows.get(ix))
                .map(|row| {
                    let picked = checked.contains(&row.issue_id);
                    let trailing = if picked {
                        Some(search_list::row_check(cx))
                    } else {
                        notes
                            .get(&row.issue_id)
                            .cloned()
                            .or_else(|| row.state_hint.map(SharedString::from))
                            .map(|note| {
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(note)
                                    .into_any_element()
                            })
                    };
                    search_list::MenuListRow {
                        id: row.issue_id.clone(),
                        body: search_list::issue_row_body(
                            Some(
                                crate::icons::resolved_status_icon(&row.resolved, cx)
                                    .xsmall()
                                    .into_any_element(),
                            ),
                            row.identifier.clone(),
                            row.title.clone(),
                            trailing,
                            cx,
                        ),
                        disabled: at_cap && !picked,
                    }
                })
                .collect()
        }),
        pick: Rc::new(move |issue_id: &str, window: &mut Window, cx: &mut App| {
            if let Some(view) = pick_view.upgrade() {
                view.update(cx, |this, cx| {
                    let on = !this.checked_issue_ids().contains(issue_id);
                    this.toggle_issue(issue_id.to_string(), on, window, cx);
                });
            }
            false
        }),
        empty: Rc::new(move |_query: &str, cx: &App| {
            let empty_pool = empty_view
                .upgrade()
                .is_none_or(|view| view.read(cx).implement_pool(cx).0.is_empty());
            if empty_pool {
                "No open issues in this team.".into()
            } else {
                "No matches. Only open issues are shown.".into()
            }
        }),
        // Open issues are synced rows: never a first load to wait out.
        loading: Rc::new(|_: &App| false),
        footer: Some(Rc::new(
            move |query: &str, close: search_list::MenuClose, _window: &mut Window, cx: &mut App| {
                let view = footer_view.upgrade()?;
                let (hidden, picked) = {
                    let this = view.read(cx);
                    let (rows, checked, _) = this.implement_pool(cx);
                    let (_, hidden, _) = this.issue_pick_memo.borrow_mut().get(&rows, &checked, query);
                    (hidden, checked.len())
                };
                let note = (hidden > 0)
                    .then(|| issue_picker::list_note(format!("+{hidden} more. Refine your search."), cx));
                // The fixture's `implementButton`: once anything is picked,
                // the footer submit closes the menu.
                let submit = (picked > 0).then(|| {
                    let view = view.downgrade();
                    h_flex().w_full().p_1().child(
                        Button::new(IMPLEMENT_SUBMIT_ID)
                            .primary()
                            .small()
                            .w_full()
                            .cursor_pointer()
                            .label(implement_button_label(picked))
                            .on_click(move |_, window, cx| {
                                close(window, cx);
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |this, cx| this.refocus_input(window, cx));
                                }
                            }),
                    )
                });
                (note.is_some() || submit.is_some()).then(|| {
                    v_flex()
                        .w_full()
                        .children(note)
                        .children(submit)
                        .into_any_element()
                })
            },
        )),
    }
}

/// Register the composer a freshly opened dialog window hosts (called by
/// [`crate::composer_dialog::open`]) so the rail's pinned action row keeps
/// lighting up while its run is composed.
pub(crate) fn register_open_dialog(view: &Entity<ChatScreenView>, cx: &mut App) {
    cx.set_global(OpenComposerDialog(view.downgrade()));
    // Escape and the titlebar close drop the window, and the view with it:
    // the global must not keep naming a composer that is gone.
    let view_id = view.entity_id();
    cx.observe_release(view, move |_, cx| clear_open_dialog(view_id, cx))
        .detach();
}

/// Forget the open dialog once `view_id`'s composer is done (its run
/// started, or its window closed). A global naming ANOTHER, newer dialog
/// is left alone.
fn clear_open_dialog(view_id: gpui::EntityId, cx: &mut App) {
    let names_this = cx
        .try_global::<OpenComposerDialog>()
        .is_some_and(|open| open.0.entity_id() == view_id);
    if names_this {
        cx.remove_global::<OpenComposerDialog>();
    }
}

/// Where a start's `sessions.send` goes ([`ChatScreenView::start_input`]).
enum StartRoute {
    /// The viewer's conversation with this agent (S-3).
    Agent(String),
    /// A new root on the picked device.
    Root,
}

/// Why [`ChatScreenView::start_input`] made no send.
enum StartBlocked {
    /// Nothing to start (no team, no prompt): the send stays inert.
    Silent,
    /// The start's error toast.
    Failed(SharedString),
}

/// EXP-1271 — a start on its way (the composer's STARTING row): the device
/// it went to, since when, and which start it is.
struct Starting {
    device: String,
    since: std::time::Instant,
    generation: u64,
    /// EXP-1537: the composer as Send found it (`composer_send`).
    sent: ComposerContent,
}

/// Review #3 — a start whose deadline passed before its send answered: its
/// generation, the draft as it was then (a late answer lands only on an
/// unchanged draft) and the timeout toast a late answer takes back.
struct LateStart {
    generation: u64,
    draft: String,
    /// EXP-1537: the composer as Send found it (`composer_send`).
    sent: ComposerContent,
    toast: Option<crate::toast::ShownToast>,
}

impl LateStart {
    fn dismiss_toast(&self, cx: &mut App) {
        if let Some(toast) = &self.toast {
            toast.dismiss(cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EXP-2855: the collapsed composer dialog is exactly as tall as its
    /// content, however many changes came in a row; capped, then scrolled.
    #[test]
    fn the_dialog_is_as_tall_as_its_content() {
        let max = px(765.);
        let mut height = px(338.);
        for content in [px(0.), px(246.), px(390.), px(430.), px(430.5), px(900.), px(286.)] {
            if let Some(next) = dialog_fit_height(content, max, height) {
                height = next;
            }
            if content > px(0.) {
                assert!((height - content.min(max)).abs() <= px(1.), "{content:?} -> {height:?}");
            }
        }
        assert_eq!(dialog_fit_height(px(286.), max, px(286.)), None);
    }

    /// EXP-1249 / S-3 — `fixtures/composer-menu.json` is the "+" menu's ×4
    /// spec: the words and concept icons row by row, `surfaces` and `when`,
    /// the Effort row's codex label, and every `cases` entry (with its
    /// `surface`) replayed through [`composer_menu_rows`].
    #[test]
    fn the_plus_menu_replays_the_composer_menu_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../packages/domain-contract/fixtures/composer-menu.json"
        ))
        .unwrap();
        assert_eq!(fixture["plusLabel"], PLUS_TOOLTIP);
        use ComposerMenuRow as R;
        let row_of = |id: &str| match id {
            "add-file" => R::AddFile,
            "implement-issue" => R::ImplementIssue,
            "prompts" => R::Prompts,
            "device" => R::Device,
            "account" => R::Account,
            "model" => R::Model,
            "repository" => R::Repository,
            "design-system" => R::DesignSystem,
            "effort" => R::Effort,
            "mcp-servers" => R::McpServers,
            "skills" => R::Skills,
            "computer-use" => R::ComputerUse,
            "-" => R::Separator,
            other => panic!("unknown composer menu row {other}"),
        };
        let surface_of = |name: &str| match name {
            "launch" => ComposerSurface::Launch,
            "session" => ComposerSurface::Session,
            "agent" => ComposerSurface::Agent,
            other => panic!("unknown surface {other}"),
        };
        let mut every = Vec::new();
        for row in fixture["rows"].as_array().unwrap() {
            if row["kind"] == "separator" {
                every.push(R::Separator);
                continue;
            }
            let id = row["id"].as_str().unwrap();
            let menu_row = row_of(id);
            assert_eq!(row["label"], menu_row.label(), "{id} label");
            use gpui_component::IconNamed as _;
            assert_eq!(
                menu_row.icon().map(|icon| icon.path()),
                crate::icons::registry::concept_by_name(row["icon"].as_str().unwrap())
                    .map(|icon| icon.path()),
                "{id} icon"
            );
            if let Some(codex) = row["codexLabel"].as_str() {
                assert_eq!(coding::CodingAgent::Codex.effort_label(), codex);
                assert_eq!(coding::CodingAgent::Claude.effort_label(), menu_row.label());
            }
            let surfaces: Vec<ComposerSurface> = row["surfaces"]
                .as_array()
                .unwrap()
                .iter()
                .map(|surface| surface_of(surface.as_str().unwrap()))
                .collect();
            assert_eq!(menu_row.surfaces(), surfaces.as_slice(), "{id} surfaces");
            every.push(menu_row);
        }
        let all = ComposerMenuConditions {
            temporary: true,
            device: true,
            account: true,
            model: true,
            repositories: true,
            mcp: true,
            mcp_pick: true,
            skills: true,
            computer_use: true,
            computer_use_pick: true,
            prompts: true,
            design_systems: true,
        };
        // #EXP-2782: Device and Account are a running chat's only.
        let launch: Vec<ComposerMenuRow> = every.iter().copied().filter(|row| !matches!(row, R::Device | R::Account)).collect();
        assert_eq!(composer_menu_rows(ComposerSurface::Launch, all), tidy_separators(launch.into_iter()), "rows order");
        let session: Vec<ComposerMenuRow> = every.iter().copied().filter(|row| row.surfaces().contains(&ComposerSurface::Session)).collect();
        assert_eq!(composer_menu_rows(ComposerSurface::Session, all), tidy_separators(session.into_iter()), "session rows order");
        for case in fixture["cases"].as_array().unwrap() {
            let when = &case["conditions"];
            // #EXP-1715: a case names only the conditions it holds.
            let flag = |key: &str| when[key].as_bool().unwrap_or(false);
            let conditions = ComposerMenuConditions {
                temporary: flag("temporary"),
                device: flag("device"),
                account: flag("account"),
                model: flag("model"),
                repositories: flag("repositories"),
                mcp: flag("mcp"),
                mcp_pick: flag("mcpPick"),
                skills: flag("skills"),
                computer_use: flag("computerUse"),
                computer_use_pick: flag("computerUsePick"),
                prompts: flag("prompts"),
                design_systems: flag("designSystems"),
            };
            let expected: Vec<ComposerMenuRow> = case["expected"]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| row_of(id.as_str().unwrap()))
                .collect();
            let surface = surface_of(case["surface"].as_str().unwrap());
            assert_eq!(composer_menu_rows(surface, conditions), expected, "{}", case["name"]);
            if surface != ComposerSurface::Launch || flag("assistant") {
                continue;
            }
            // The same launch case off a REAL launch-menu state.
            let menu = launch_options::ComposerMenu {
                local: false,
                effort_label: "Effort",
                effort_choices: &[("High", "high")],
                effort_picked: "high".into(),
                mcp_servers: if conditions.mcp {
                    vec![launch_options::McpServerOption {
                        id: "m-1".into(),
                        name: "Linear".into(),
                        blocked: None,
                        enabled_by_default: true,
                        url: None,
                        command: None,
                        team_name: None,
                    }]
                } else {
                    Vec::new()
                },
                mcp_selected: Vec::new(),
                skills_count: usize::from(conditions.skills),
                skills_picked: 0,
                computer_use: conditions.computer_use.then_some(false),
            };
            let repos = if conditions.repositories { 2 } else { 1 };
            // Off real state the rows match the fixture's conditions.
            assert_eq!(
                composer_menu_rows(
                    ComposerSurface::Launch,
                    ComposerMenuConditions::launch(
                        &menu,
                        conditions.temporary,
                        // #FEED-316: a picked agent's device offering it.
                        (!conditions.temporary && conditions.computer_use_pick && conditions.computer_use)
                            .then_some(false),
                        repos,
                        conditions.prompts,
                        conditions.design_systems
                    )
                ),
                expected,
                "{} (from state)",
                case["name"]
            );
        }
        // The issue picker's footer submit (`implementButton`, its test id
        // and every `implementLabels` case).
        assert_eq!(fixture["testIds"]["implementSubmit"], IMPLEMENT_SUBMIT_ID);
        assert_eq!(fixture["implementButton"]["one"], implement_button_label(1));
        assert_eq!(
            fixture["implementButton"]["many"]
                .as_str()
                .unwrap()
                .replace("{n}", "7"),
            implement_button_label(7)
        );
        for case in fixture["implementLabels"].as_array().unwrap() {
            let count = case["count"].as_u64().unwrap() as usize;
            assert_eq!(case["expected"], implement_button_label(count));
        }
    }

    /// #EXP-2746 (composer-menu.json, phone-runner.json): a phone picked =
    /// Model only among the runner rows (Device and Account live in the
    /// context row, #EXP-2668); no Repository, Effort, MCP servers, Skills
    /// or Computer use, and no stray separator.
    #[test]
    fn a_phone_launch_menu_keeps_the_model_only() {
        use ComposerMenuRow as R;
        let local = launch_options::ComposerMenu::local();
        let conditions = ComposerMenuConditions::launch(&local, true, None, 3, true, true);
        assert_eq!(
            launch_menu_rows(conditions, Some(&local)),
            vec![R::AddFile, R::ImplementIssue, R::Prompts, R::Separator, R::Model]
        );
        // A desktop keeps every row it had.
        let desktop = launch_options::ComposerMenu { local: false, effort_choices: &[("High", "high")], ..local.clone() };
        let conditions = ComposerMenuConditions::launch(&desktop, true, None, 3, true, true);
        assert_eq!(launch_menu_rows(conditions, Some(&desktop)), composer_menu_rows(ComposerSurface::Launch, conditions));
        assert!(launch_menu_rows(conditions, Some(&desktop)).contains(&R::Effort));
        assert!(launch_menu_rows(conditions, Some(&desktop)).contains(&R::Repository));
        // #EXP-2772: a desktop's Temporary session picks its design system.
        assert!(launch_menu_rows(conditions, Some(&desktop)).contains(&R::DesignSystem));
    }

    /// #EXP-2746: a phone's Model row = its models by label, the pick's
    /// label as the value.
    #[test]
    fn a_phone_model_row_reads_the_local_pick() {
        let runner = RunnerMenu {
            local_models: domain::phone_runner::local_model_choices(None),
            model_picked: "qwen3.5-0.8b".into(),
            ..RunnerMenu::default()
        };
        assert_eq!(runner.model_value().as_deref(), Some("Qwen 3.5 0.8B"));
        let other = RunnerMenu { model_picked: "qwen3.5-2b".into(), ..runner.clone() };
        assert_ne!(runner.content_key(), other.content_key());
    }

    /// EXP-993: the Repository pin seeds itself with the FIRST connected
    /// repo, whatever the count. A repo-less seed used to be the default
    /// with two or more, which quietly sent the common case to a scratch dir
    /// and made the agent ask; there is no repo-less ENTRY any more, so the
    /// seed has to be a real repo. Only a team with none stays repo-less.
    #[test]
    fn the_repository_pin_seeds_the_first_repo() {
        let row = |id: &str, full_name: &str| ActionRepoRow {
            id: id.to_string(),
            full_name: full_name.to_string(),
        };
        let only = action_run::preselect_repo(&[row("repo-1", "niach/exponential")]);
        assert_eq!(only.map(|repo| repo.id), Some("repo-1".to_string()));
        assert!(action_run::preselect_repo(&[]).is_none());
        let several = action_run::preselect_repo(&[
            row("repo-1", "niach/exponential"),
            row("repo-2", "niach/other"),
        ]);
        assert_eq!(several.map(|repo| repo.id), Some("repo-1".to_string()));
    }

    /// EXP-825: the field's hint follows the subject like the web
    /// `composerPlaceholder`: no subject asks the home's question, any
    /// picked subject takes extra instructions (NEW-2: prompts carry no
    /// composer hint).
    /// S-3 — composer-home.json `agentRow.subjectCases`: issues or a prompt
    /// as the subject move the agent row to Temporary session; no subject
    /// keeps the pick.
    #[test]
    fn the_agent_row_follows_a_launch_subject() {
        let temporary = Some("temporary".to_string());
        let issues = Subject::Issues(IssueSubject {
            rows: Rc::new(Vec::new()),
            checked: HashSet::new(),
            repos: HashMap::new(),
        });
        assert_eq!(agent_pick_after_subject(&issues, Some("g-me")), temporary);
        assert_eq!(agent_pick_after_subject(&issues, None), temporary);
        let prompt = Subject::Action(ActionSubject { action_id: "p-1".into() });
        assert_eq!(agent_pick_after_subject(&prompt, Some("g-b")), temporary);
        assert_eq!(agent_pick_after_subject(&Subject::None, Some("g-me")).as_deref(), Some("g-me"));
        assert_eq!(agent_pick_after_subject(&Subject::None, None), None);
    }

    fn issue_subject(ids: &[&str]) -> Subject {
        let rows: Vec<IssueRow> = ids
            .iter()
            .map(|id| IssueRow {
                issue_id: id.to_string(),
                board_id: "b".to_string(),
                identifier: format!("APP-{id}"),
                title: "t".to_string(),
                description: None,
                created_at: None,
                updated_at: None,
                status: domain::enums::IssueStatus::Backlog,
                priority: domain::enums::IssuePriority::None,
                resolved: domain::statuses::constructed_default(domain::enums::IssueStatus::Backlog),
                state_hint: None,
            })
            .collect();
        Subject::Issues(IssueSubject {
            rows: Rc::new(rows),
            checked: ids.iter().map(|id| id.to_string()).collect(),
            repos: HashMap::new(),
        })
    }

    fn fixture_subject(value: &serde_json::Value) -> Subject {
        match value["kind"].as_str() {
            Some("issues") => {
                let ids: Vec<&str> = value["ids"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect();
                issue_subject(&ids)
            }
            Some("prompt") => Subject::Action(ActionSubject { action_id: value["id"].as_str().unwrap().to_string() }),
            _ => Subject::None,
        }
    }

    fn subject_value(subject: &Subject) -> serde_json::Value {
        match subject {
            Subject::None => serde_json::Value::Null,
            Subject::Issues(_) => serde_json::json!({ "kind": "issues", "ids": forwarded_issue_ids(subject) }),
            Subject::Action(action) => serde_json::json!({ "kind": "prompt", "id": action.action_id }),
        }
    }

    fn agent_row_fixture(block: &str) -> Vec<serde_json::Value> {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../packages/domain-contract/fixtures/composer-home.json"
        ))
        .unwrap();
        let cases = fixture["agentRow"][block].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        cases
    }

    /// EXP-1450 — composer-home.json `agentRow.pickCases`, through the
    /// composer's own pick (`pick_agent` → [`apply_row_pick`]): issue chips
    /// survive any tap; only a prompt goes, and only for an agent.
    #[test]
    fn a_row_pick_keeps_the_issue_subject() {
        for case in agent_row_fixture("pickCases") {
            let mut subject = fixture_subject(&case["subject"]);
            let mut pick = None;
            let pick_id = case["pick"].as_str().unwrap().to_string();
            apply_row_pick(&mut subject, &mut pick, pick_id.clone());
            assert_eq!(subject_value(&subject), case["expected"], "{}", case["name"]);
            assert_eq!(pick, Some(pick_id), "{}", case["name"]);
        }
    }

    /// EXP-1450 — `agentRow.controlCases`: start coding from an issue, then
    /// switch a control. The agent row is replayed through the composer's
    /// pick (every circle, tapped in turn, then back); every other control
    /// is launch state (`DevicePick`, `LaunchOptionsSection`) that holds no
    /// subject, so the subject must come out of the whole sequence intact.
    #[test]
    fn the_controls_keep_the_issue_subject() {
        for case in agent_row_fixture("controlCases") {
            let mut subject = fixture_subject(&case["subject"]);
            // The seed (`apply_seed`): issues start the row on Temporary session.
            let mut pick = agent_pick_after_subject(&subject, None);
            assert_eq!(pick.as_deref(), Some("temporary"), "{}", case["name"]);
            match case["control"].as_str().unwrap() {
                "agentRow" => {
                    for circle in ["g-me", "g-b", "temporary", "g-me"] {
                        apply_row_pick(&mut subject, &mut pick, circle.to_string());
                        assert_eq!(subject_value(&subject), case["expected"], "{} ({circle})", case["name"]);
                    }
                }
                "device" | "agent" | "account" | "model" | "effort" | "repository" | "work" | "mcp" => {}
                other => panic!("controlCases names an unknown control `{other}`: wire it here"),
            }
            assert_eq!(subject_value(&subject), case["expected"], "{}", case["name"]);
        }
    }

    /// EXP-1450: a picked agent gets the chipped issues forwarded as the
    /// send's `issueIds` (web `buildSendInput`), in the picker's order.
    #[test]
    fn a_to_agent_send_forwards_the_issue_ids() {
        let subject = issue_subject(&["i-2", "i-1"]);
        assert_eq!(forwarded_issue_ids(&subject), vec!["i-2".to_string(), "i-1".to_string()]);
        assert!(forwarded_issue_ids(&Subject::None).is_empty());
        let prompt = Subject::Action(ActionSubject { action_id: "p-1".into() });
        assert!(forwarded_issue_ids(&prompt).is_empty());
    }

    /// EXP-1686: the refs lead the text of a to-agent send (before it seals);
    /// an empty text with no issues stays omitted from the wire.
    #[test]
    fn a_to_agent_send_writes_the_refs_into_the_text() {
        let subject = issue_subject(&["i-2", "i-1"]);
        let bare = agent_forward_input("t", "a", &subject, "  ", Vec::new());
        assert_eq!(bare.text.as_deref(), Some("#APP-i-2 #APP-i-1"));
        assert_eq!(bare.issue_ids, Some(vec!["i-2".to_string(), "i-1".to_string()]));
        let worded = agent_forward_input("t", "a", &subject, "Please look.\n", Vec::new());
        assert_eq!(worded.text.as_deref(), Some("#APP-i-2 #APP-i-1\n\nPlease look."));
        let none = agent_forward_input("t", "a", &Subject::None, "  ", Vec::new());
        assert_eq!(none.text, None);
        assert_eq!(none.issue_ids, None);
        let plain = agent_forward_input("t", "a", &Subject::None, " Hello ", Vec::new());
        assert_eq!(plain.text.as_deref(), Some("Hello"));
    }

    #[test]
    fn composer_placeholder_follows_the_subject() {
        // EXP-1253: no subject = the home's question.
        assert_eq!(CHAT_PLACEHOLDER, "What do you want to build?");
        assert_eq!(SUBJECT_PLACEHOLDER, "Additional instructions (optional)…");
        assert_eq!(placeholder_for_subject(&Subject::None), CHAT_PLACEHOLDER);
        let prompt = Subject::Action(ActionSubject { action_id: "p-1".to_string() });
        assert_eq!(placeholder_for_subject(&prompt), SUBJECT_PLACEHOLDER);
        let issues = Subject::Issues(IssueSubject {
            rows: Rc::default(),
            checked: HashSet::new(),
            repos: HashMap::new(),
        });
        assert_eq!(placeholder_for_subject(&issues), SUBJECT_PLACEHOLDER);
        // S-3: the agent row's pick never moves the subject, so an agent
        // picked keeps the home question (iOS / web parity).
    }
}
