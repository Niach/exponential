//! Chat 58cb32df (#EXP-1373): CHATS, the desktop twin of
//! `packages/domain-contract/src/chats.ts` (iOS ExpCore `Chats.swift`,
//! Android `domain/Chats.kt`), replaying EVERY case group (#EXP-1380: the
//! IDE's Chats page paints the same list): the list ([`chat_list`],
//! [`chat_preview`], [`chat_time_label`],
//! [`unread_count`]), the context menus ×4
//! ([`chat_menu_entries`], [`agent_menu_entries`]), the transcript's
//! command dividers ([`command_divider`]) + its window ([`TranscriptSpec`],
//! [`transcript_window_start`]),
//! the surface card's reply rule ([`surface_reply`]) + its ENTER motion
//! spec, [`plain_line`], and the lists' per-conversation digest
//! ([`digest_messages`], `digestCases`), and #EXP-1388's selection + archive
//! ([`chat_selection_actions`], [`chat_selection_range`], [`chats_unread`],
//! [`chat_delete_title`], #EXP-2666 [`chats_mark_all_read`]), and #FEED-191's list sections ([`chat_sections`]), and #EXP-1836's board My issues ([`board_mine_issues`]).
//! Byte-locked by `fixtures/chats.json`; pure.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::rows::{AppRow, MessageRow, SessionReadRow, SessionRow};
use crate::session_tree::{
    iso_ms, chat_row_lead_pr, chat_row_mark_state, AgentRow, PrLead, SessionState, ChatRowWord, ChatsListGroup,
    ChatsListKey,
};

runtime_fixture! { const CHATS_JSON = "chats.json"; }

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsMenuCopy {
    pub delete: String,
    pub compact: String,
    pub new_conversation: String,
    pub settings: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatsConfirmCopy {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsToastCopy {
    pub delete_failed: String,
    /// #EXP-1388: a selection action that failed for some chat.
    pub selection_failed: String,
    /// #EXP-1388: a selection action failed for some of the chats (`{n} of {m}`).
    pub selection_partial: String,
}

/// S-3: `copy.stopTurn`, the composer stop-turn's toasts ×4.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsStopTurnCopy {
    /// A refused `sessions.stop`.
    pub failed: String,
    /// `sessions.stop` returned `delivered: false` (the relay reached no device).
    pub not_delivered: String,
}

/// `copy.selection` (#EXP-1388: the Chats multi-selection).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsSelectionCopy {
    pub select: String,
    /// `{n}`: the bare count (the issue bulk bar's).
    pub count: String,
    pub mark_read: String,
    pub mark_unread: String,
    /// #EXP-2666: the Chats page header's Mark all read.
    pub mark_all_read: String,
    pub archive: String,
    pub unarchive: String,
    pub delete: String,
    /// `Delete {n} chats?`.
    pub confirm_delete_many: String,
}

/// `copy.archived` (#EXP-1388: the Archived entry + page).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatsArchivedCopy {
    pub entry: String,
    pub title: String,
    pub empty: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatsDividerCopy {
    pub new: String,
    pub compact: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatsTabCopy {
    pub chats: String,
    pub teams: String,
    pub assistant: String,
    pub new: String,
    /// #EXP-2171: the phones' last tab is More (Devices · CI · Settings).
    pub more: String,
}

/// `copy.headers` (#EXP-1384: the phone page header's titles).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatsHeaderCopy {
    pub chats: String,
    pub teams: String,
    pub settings: String,
    pub devices: String,
    pub agent: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatsNewMenuCopy {
    pub issue: String,
    pub chat: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsPreviewCopy {
    pub working: String,
    pub question: String,
    pub plan: String,
    pub you: String,
    /// #EXP-1990: `{name}: {text}`, a teammate's line.
    pub member: String,
    pub picture: String,
    pub surface: String,
    pub empty: String,
    pub ask_question_lead: String,
    pub ask_plan_lead: String,
    pub ask_private_question_lead: String,
    pub ask_private_plan_lead: String,
    pub question_private: String,
    pub plan_private: String,
    pub private_reply_lead: String,
    pub private_report_lead: String,
    pub private_pr_lead: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsTimeCopy {
    pub yesterday: String,
    pub weekdays_short: Vec<String>,
    pub months_short: Vec<String>,
}

/// `chats.json` `copy` (the parts the IDE and its styleguide twins paint).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsCopy {
    pub title: String,
    pub tabs: ChatsTabCopy,
    pub headers: ChatsHeaderCopy,
    pub new_menu: ChatsNewMenuCopy,
    pub preview: ChatsPreviewCopy,
    pub menu: ChatsMenuCopy,
    pub confirm_delete: ChatsConfirmCopy,
    pub toasts: ChatsToastCopy,
    pub stop_turn: ChatsStopTurnCopy,
    pub dividers: ChatsDividerCopy,
    pub superseded: String,
    /// `shell.boardChips`' labels (the board's pills).
    pub board_chips: ChatBoardChipsCopy,
    pub inbox: String,
    pub time: ChatsTimeCopy,
    pub load_earlier: String,
    pub working: String,
    pub selection: ChatsSelectionCopy,
    pub archived: ChatsArchivedCopy,
    /// S-3: the section headers while an agent row exists (`Agents`,
    /// `Chats`).
    pub sections: ChatsSectionsCopy,
    /// #EDE-98: the chat marks' accessible labels ([`chat_marks`]).
    pub marks: ChatMarksCopy,
}

/// #EDE-98 `copy.marks`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatMarksCopy {
    pub team: String,
    pub unencrypted: String,
}

/// S-3: `copy.sections`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatsSectionsCopy {
    pub agents: String,
    /// #EXP-1733: the APPS section between the agents and the sessions.
    pub apps: String,
    /// #FEED-191: the list's sections (`chat_sections`).
    pub needs_you: String,
    pub working: String,
    pub unread: String,
    pub chats: String,
}

/// `copy.boardChips`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatBoardChipsCopy {
    pub all: String,
    pub mine: String,
    pub drafts: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsTestIds {
    pub chat_row: String,
    pub surface_card: String,
    pub divider: String,
    pub load_earlier: String,
    pub jump_to_bottom: String,
    /// #EXP-1388: the Archived entry row.
    pub chat_archived: String,
    /// #EXP-1388: the selection bar (the issue bar's id).
    pub selection_bar: String,
    /// #EXP-1733: an app row of the list.
    pub app_row: String,
    /// #EXP-1836: the board's tab strip (`shell.boardChips`).
    pub board_chip: String,
    /// #EDE-98: the chat marks.
    pub chat_mark_team: String,
    pub chat_mark_unencrypted: String,
}

/// `transcript` (#EXP-1380 WINDOW + FOLLOW): a chat paints its newest
/// `window` rows, `Load earlier` widens by `window_step`; the transcript
/// follows the tail within `follow_slack` px of the bottom.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSpec {
    pub window: usize,
    pub window_step: usize,
    pub follow_slack: f32,
    /// #EXP-2520: the new-messages hint's cap (`CountBadge` max).
    pub hint_max: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceEnterFrame {
    pub from_opacity: f32,
    pub from_translate_y: f32,
    pub from_scale: f32,
    /// A motion duration token (`slow`).
    pub duration: String,
    /// A motion ease token (`decelerate`).
    pub ease: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceEnterChildren {
    pub from_opacity: f32,
    pub from_translate_y: f32,
    pub duration: String,
    pub ease: String,
    pub stagger_ms: u64,
    pub max_staggered: usize,
    pub start_after_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceEnterGlow {
    pub from_opacity: f32,
    pub duration: String,
    pub ease: String,
}

/// `surfaceCard.enter`: the live-arrival animation (motion tokens only).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SurfaceEnter {
    pub frame: SurfaceEnterFrame,
    pub children: SurfaceEnterChildren,
    pub glow: SurfaceEnterGlow,
}

impl SurfaceEnter {
    /// The delay before the `index`th first-level child enters: the start,
    /// then `staggerMs` apart; children past `maxStaggered` share the last.
    pub fn child_delay_ms(&self, index: usize) -> u64 {
        let slot = index.min(self.children.max_staggered.saturating_sub(1));
        self.children.start_after_ms + self.children.stagger_ms * slot as u64
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceCardSpec {
    pub reply_event: String,
    pub surface_max_bytes: usize,
    pub surface_max_components: usize,
    pub enter: SurfaceEnter,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AgentMenuSpec {
    pub sends: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsShell {
    /// The phone bar's tabs in order (#EXP-2109).
    pub tabs: Vec<String>,
    pub dock: ChatsDock,
    pub new_menu: ChatsNewMenu,
    /// A running app's own screens bar.
    pub bar: ChatsBar,
    pub header: ChatsHeader,
    pub chat_header: ChatsChatHeader,
    pub lead_disc: f32,
    /// Touch-only select badge on a selected row's disc (#EXP-1388); the IDE keeps the checkbox column.
    pub select_badge: f32,
    pub select_badge_ring: f32,
    pub select_badge_glyph: f32,
    /// The badge's corner: THE checkbox square, never a disc.
    pub select_badge_radius: f32,
    /// The Archived row's plain ui-archive glyph, no disc behind it (#EXP-1388).
    pub archived_glyph: f32,
    /// S-3: a DONE chat's row opacity ([`ChatRow::dim`]).
    pub dim_opacity: f32,
    /// S-3: the chat row's lead glyph concept (`action-chat`; needs you =
    /// that glyph + the amber badge). Never the brand mark.
    pub chat_lead: String,
    /// #EDE-98: a chat mark's glyph size and its gap after the title.
    pub mark_glyph: f32,
    pub mark_gap: f32,
}

/// `shell.bar.drag`: the selection lens.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsBarDrag {
    pub lens_scale: f32,
    pub cancel_distance: f32,
}

/// `shell.bar` (#EXP-1384): a running app's floating screens capsule.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsBar {
    pub height: f32,
    pub padding: f32,
    pub gap: f32,
    pub tab_min_width: f32,
    pub tab_padding_x: f32,
    pub drag: ChatsBarDrag,
}

/// `shell.dock` (#EXP-2109): the phone's docked bar.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ChatsDock {
    pub height: f32,
    pub icon: f32,
    pub label: f32,
    pub gap: f32,
    pub disc: f32,
    pub mark: f32,
    pub raise: f32,
    pub ring: f32,
    pub glow: f32,
}

/// `shell.newMenu` (#EXP-2109): the New cell's popup.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsNewMenu {
    pub items: Vec<String>,
    pub width: f32,
    pub row_height: f32,
    pub radius: f32,
    pub gap: f32,
}

/// `shell.header` (#EXP-1384): the phone page header.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ChatsHeader {
    pub pages: Vec<String>,
    pub buttons: Vec<String>,
    pub circle: f32,
}

/// `shell.chatHeader` (#EXP-1688): the chat header on a phone.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsChatHeader {
    pub row: f32,
    pub padding_x: f32,
    pub gap: f32,
    pub button: f32,
    pub glyph: f32,
    pub disc: f32,
    pub disc_glyph: f32,
    pub disc_gap: f32,
    pub title: f32,
    pub subtitle: f32,
}

/// `fixtures/chats.json` minus its cases.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsSpec {
    pub copy: ChatsCopy,
    pub test_ids: ChatsTestIds,
    pub agent_menu: AgentMenuSpec,
    pub surface_card: SurfaceCardSpec,
    pub shell: ChatsShell,
    pub transcript: TranscriptSpec,
    pub agent_hint: AgentHintSpec,
}

/// #EXP-1383: the agent chat's "Instructions changed" Dock banner row
/// (dock.json kind `banner`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AgentHintBanner {
    pub id: String,
    /// An icon concept (`ui-info`).
    pub icon: String,
    pub label: String,
    pub text: String,
    pub tone: String,
    /// The action word; it sends [`AgentHintSpec::sends`].
    pub action: String,
}

/// #EXP-1383 `agentHint` minus its cases.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AgentHintSpec {
    pub banner: AgentHintBanner,
    /// `/new` (the agent menu's New conversation).
    pub sends: String,
}

pub static CHATS: LazyLock<ChatsSpec> = LazyLock::new(|| serde_json::from_str(CHATS_JSON).expect("chats.json parses"));

/// A chat row's context-menu entry (S-3: Delete only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatMenuEntry {
    Delete,
}

impl ChatMenuEntry {
    /// The fixture key (`delete`).
    pub fn key(self) -> &'static str {
        match self {
            Self::Delete => "delete",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Delete => &CHATS.copy.menu.delete,
        }
    }

    /// The icon concept (`ui-delete`).
    pub fn icon(self) -> &'static str {
        match self {
            Self::Delete => "ui-delete",
        }
    }

    pub fn destructive(self) -> bool {
        true
    }

    /// Asks `copy.confirmDelete` first.
    pub fn deletes(self) -> bool {
        self.destructive()
    }
}

/// A chat row's context menu ×4 (`menuCases`): S-3 (owner 2026-10-28) no
/// Stop/End anywhere: Delete for a viewer who can steer the chat and may
/// delete it (the chat's starter or a team owner, the server's
/// `sessions.delete` rule, which ends what is live first); else nothing.
pub fn chat_menu_entries(_root_status: &str, can_steer: bool, can_delete: bool) -> Vec<ChatMenuEntry> {
    if can_steer && can_delete {
        vec![ChatMenuEntry::Delete]
    } else {
        Vec::new()
    }
}

/// The agent chat's menu entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentMenuEntry {
    Compact,
    NewConversation,
    Settings,
}

impl AgentMenuEntry {
    pub fn key(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::NewConversation => "newConversation",
            Self::Settings => "settings",
        }
    }

    pub fn label(self) -> &'static str {
        let menu = &CHATS.copy.menu;
        match self {
            Self::Compact => &menu.compact,
            Self::NewConversation => &menu.new_conversation,
            Self::Settings => &menu.settings,
        }
    }

    /// The icon concept.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Compact => "coding-compact",
            Self::NewConversation => "ui-clean",
            Self::Settings => "nav-settings",
        }
    }

    /// The builtin line a pick sends (`agentMenu.sends`): Compact and New
    /// conversation, one path with the typed command.
    pub fn sends(self) -> Option<&'static str> {
        CHATS.agent_menu.sends.get(self.key()).map(String::as_str)
    }
}

/// The agent chat's header menu (and its rail row's right-click) ×4
/// (`agentMenuCases`). S-3: no Stop (the composer's stop-turn is the one).
pub fn agent_menu_entries(_busy: bool, is_owner: bool) -> Vec<AgentMenuEntry> {
    let mut entries = vec![AgentMenuEntry::Compact, AgentMenuEntry::NewConversation];
    if is_owner {
        entries.push(AgentMenuEntry::Settings);
    }
    entries
}

/// A builtin command line's divider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DividerKind {
    New,
    Compact,
}

impl DividerKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::New => &CHATS.copy.dividers.new,
            Self::Compact => &CHATS.copy.dividers.compact,
        }
    }

    /// The icon concept (`ui-clean` | `coding-compact`).
    pub fn icon(self) -> &'static str {
        match self {
            Self::New => "ui-clean",
            Self::Compact => "coding-compact",
        }
    }
}

/// A person's builtin command line (`/new`, `/compact …`): the transcript
/// paints it as a divider, never a bubble (`dividerCases`).
pub fn command_divider(body: &str) -> Option<DividerKind> {
    let text = body.trim();
    if text == "/new" {
        Some(DividerKind::New)
    } else if text == "/compact" || text.starts_with("/compact ") {
        Some(DividerKind::Compact)
    } else {
        None
    }
}

/// #EXP-1383 (`agentHint.cases`, TS `agentInstructionsChanged`): the agent
/// chat's root session fetched its brief BEFORE the agent's instructions last
/// changed. Either stamp missing (or unparseable) = no hint; equal = current.
pub fn agent_instructions_changed(session_stamp: Option<&str>, agent_stamp: Option<&str>) -> bool {
    let (Some(session), Some(agent)) = (
        session_stamp.and_then(crate::activity_fold::parse_instant),
        agent_stamp.and_then(crate::activity_fold::parse_instant),
    ) else {
        return false;
    };
    session < agent
}

/// A press inside an inline preview (`replyCases`): an event named `reply`
/// with a non-empty `context.text` posts that text as the person's
/// message; anything else does nothing.
pub fn surface_reply(name: Option<&str>, context: Option<&Value>) -> Option<String> {
    if name != Some(CHATS.surface_card.reply_event.as_str()) {
        return None;
    }
    let text = context?.get("text")?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Markdown → one plain line (`plainCases`).
pub fn plain_line(markdown: &str) -> String {
    // #EXP-2547: hand-scanned (no regex on the phones), the same rules.
    crate::plain_text::plain_line(markdown)
}

// ---------------------------------------------------------------------------
// LIST (#EXP-1380: every form factor, the IDE included)
// ---------------------------------------------------------------------------

/// A row's lead disc content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatLead {
    NeedsYou,
    Working,
    Open,
    Merged,
    Waiting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatPreviewKind {
    Working,
    Question,
    Plan,
    You,
    /// #EXP-1990: a teammate's text, under their name; drawn as `You`.
    Member,
    Agent,
    Picture,
    Surface,
    New,
    Compact,
    Empty,
    /// EXP-1459: the previewed message is sealed and does not open here.
    Locked,
}

/// A row's preview line: the whole line as painted (prefix included).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChatPreview {
    pub kind: ChatPreviewKind,
    pub text: String,
}

/// One row of the Chats list.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRow {
    pub session_id: String,
    pub team_id: String,
    pub title: String,
    pub device_id: Option<String>,
    pub group: ChatsListKey,
    pub lead: ChatLead,
    pub preview: ChatPreview,
    pub activity_at: String,
    pub time: String,
    /// Agent messages in the ROOT conversation newer than the root's read.
    pub unread_count: usize,
    pub needs_you: bool,
    pub busy: bool,
    pub word: Option<ChatRowWord>,
    /// #NEW-49: what the idle root waits on (the `Waiting` word's labels,
    /// `session_tree::chat_row_word_text`); never serialized (the fixture's
    /// row leaves it to the word).
    #[serde(default, skip_serializing)]
    pub waiting: Option<String>,
    /// #FEED-263: the row's wall (the `Wall` word's kind and device,
    /// `session_tree::chat_row_word_text_wall`); never serialized (the
    /// fixture's row leaves it to the word).
    #[serde(default, skip_serializing)]
    pub wall: Option<crate::session_tree::TreeWall>,
    /// S-3: the chat is DONE (every PR of the root merged and nothing works
    /// or needs you): it stays in the list, dimmed (`shell.dimOpacity`).
    pub dim: bool,
}

/// The chip counts (All has none).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatList {
    pub rows: Vec<ChatRow>,
    /// #EXP-1388: archived chats of the active team (the Archived entry).
    pub archived: usize,
}

/// #EXP-1388: the list's view: the chats, or the Archived page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatListView {
    #[default]
    List,
    Archived,
}

/// #EXP-2067 (chat-express.json `previewCases`): an `action` card's row
/// previews too.
const PREVIEW_CARDS: [&str; 6] = ["question", "plan", "ask", "picture", "surface", "action"];

fn ms(iso: Option<&str>) -> Option<i64> {
    iso.filter(|value| !value.is_empty()).and_then(iso_ms)
}

fn card_kind(message: &MessageRow) -> Option<&str> {
    message.card.as_ref()?.get("kind")?.as_str()
}

/// JS `String(value ?? '')`.
fn card_text(message: &MessageRow, key: &str) -> String {
    match message.card.as_ref().and_then(|card| card.get(key)) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(other) => other.to_string(),
    }
}

fn is_author(message: &MessageRow, kind: &str) -> bool {
    message.author_kind.as_deref() == Some(kind)
}

/// A plan / question card's preview line. #EXP-1399: an `ask` mirror reads
/// its body, the bus's `askText` (`Asks: <question>` on its first line with
/// text | `Proposes a plan:` then the plan's first block), which the list
/// digest keeps too. A PRIVATE origin (the server's neutral body, or a
/// session outside `visible`) shows the private copy, never its text.
pub fn ask_preview(message: &MessageRow, visible: Option<&HashSet<&str>>) -> ChatPreview {
    let copy = &CHATS.copy.preview;
    let fill = |kind: ChatPreviewKind, text: &str| {
        let template = if kind == ChatPreviewKind::Plan { &copy.plan } else { &copy.question };
        ChatPreview { kind, text: template.replace("{text}", text) }
    };
    match card_kind(message) {
        // #EXP-2296: `planPreviewText` (a digest's cut `plan`, else the pages).
        Some("plan") => {
            let card = message.card.as_ref().cloned().unwrap_or(Value::Null);
            return fill(ChatPreviewKind::Plan, &plain_line(&crate::plan_card::plan_preview_text(&card)));
        }
        Some("ask") => {}
        _ => return fill(ChatPreviewKind::Question, &plain_line(&card_text(message, "question"))),
    }
    let body = message.body.as_deref().unwrap_or_default().trim();
    let plan = body.starts_with(copy.ask_plan_lead.as_str()) || body.starts_with(copy.ask_private_plan_lead.as_str());
    let origin = match message.card.as_ref().and_then(|card| card.get("sessionId")) {
        Some(Value::String(id)) => id.as_str(),
        _ => message.author_session_id.as_deref().unwrap_or_default(),
    };
    let hidden = body.starts_with(copy.ask_private_plan_lead.as_str())
        || body.starts_with(copy.ask_private_question_lead.as_str())
        || visible.is_some_and(|ids| !ids.contains(origin));
    if hidden {
        return if plan {
            ChatPreview { kind: ChatPreviewKind::Plan, text: copy.plan_private.clone() }
        } else {
            ChatPreview { kind: ChatPreviewKind::Question, text: copy.question_private.clone() }
        };
    }
    if let Some(rest) = body.strip_prefix(copy.ask_plan_lead.as_str()) {
        let block = crate::plain_text::before_blank_line(rest.trim());
        return fill(ChatPreviewKind::Plan, &plain_line(block));
    }
    let first = body.split('\n').find(|line| !plain_line(line).is_empty()).unwrap_or_default();
    let first = first.strip_prefix(copy.ask_question_lead.as_str()).unwrap_or(first);
    fill(ChatPreviewKind::Question, &plain_line(first))
}

/// The root conversation's preview line (`previewCases`). `messages` may
/// hold other sessions' rows: only `root_id`'s own count. `visible` = the
/// viewer's synced session ids (`None` = no check, #EXP-1399 review).
/// #EXP-1990: `me` = the viewer, `members` = the team's members by id: a
/// person's text by anyone else reads `copy.preview.member` with their name.
/// EXP-1459: a sealed message that does not open here
/// (sealed-content.json `placeholder`).
fn locked_preview(reason: crate::sealed::LockedReason) -> ChatPreview {
    ChatPreview { kind: ChatPreviewKind::Locked, text: crate::sealed::PLACEHOLDER.text(reason).to_string() }
}

pub fn chat_preview(
    root_id: &str,
    messages: &[&MessageRow],
    needs_you: bool,
    busy: bool,
    visible: Option<&HashSet<&str>>,
    me: Option<&str>,
    members: Option<&HashMap<String, String>>,
) -> ChatPreview {
    let copy = &CHATS.copy.preview;
    let mut own: Vec<&MessageRow> = messages
        .iter()
        .copied()
        .filter(|m| m.session_id == root_id && (is_author(m, "user") || is_author(m, "agent")))
        .filter(|m| m.locked().is_some() || match m.card.as_ref() {
            Some(_) => card_kind(m).is_some_and(|kind| PREVIEW_CARDS.contains(&kind)),
            None => !crate::transcript_grouping::is_blank_text(m.body.as_deref().unwrap_or_default()),
        })
        .collect();
    own.sort_by(|a, b| {
        ms(b.created_at.as_deref())
            .unwrap_or(0)
            .cmp(&ms(a.created_at.as_deref()).unwrap_or(0))
            .then_with(|| b.id.cmp(&a.id))
    });
    let fill = |template: &str, text: &str| template.replace("{text}", &plain_line(text));
    let asked = |message: &MessageRow| ask_preview(message, visible);
    if needs_you {
        let waiting = own.iter().find(|m| {
            m.answered_at.is_none() && matches!(card_kind(m), Some("question" | "plan" | "ask"))
        });
        if let Some(waiting) = waiting {
            return match waiting.locked() {
                Some(reason) => locked_preview(reason),
                None => asked(waiting),
            };
        }
    }
    if busy {
        return ChatPreview { kind: ChatPreviewKind::Working, text: copy.working.clone() };
    }
    let Some(newest) = own.first() else {
        return ChatPreview { kind: ChatPreviewKind::Empty, text: copy.empty.clone() };
    };
    if let Some(reason) = newest.locked() {
        return locked_preview(reason);
    }
    let body = newest.body.as_deref().unwrap_or_default();
    if is_author(newest, "user") {
        // #EXP-2067 (chat-express.json `previewCases`): an action row reads
        // as its body, else as its marker.
        if card_kind(newest) == Some("action") {
            if let Some(name) = newest.card.as_ref().and_then(|card| card.get("name")).and_then(Value::as_str) {
                if command_divider(body).is_none() {
                    let line = plain_line(body);
                    return ChatPreview {
                        kind: ChatPreviewKind::You,
                        text: if line.is_empty() { crate::chat_express::action_marker(name, None) } else { copy.you.replace("{text}", &line) },
                    };
                }
            }
        }
        return match command_divider(body) {
            Some(divider) => ChatPreview {
                kind: match divider {
                    DividerKind::New => ChatPreviewKind::New,
                    DividerKind::Compact => ChatPreviewKind::Compact,
                },
                text: divider.label().to_string(),
            },
            // #EXP-1990: a teammate's line (a shared chat, a team agent's
            // group chat) reads under their name; an unnamed author (an
            // older digest) = you.
            None => match (newest.author_id.as_deref().filter(|id| !id.is_empty()), me.filter(|me| !me.is_empty())) {
                (Some(author), Some(me)) if author != me => {
                    let name = members
                        .and_then(|members| members.get(author))
                        .map_or(crate::transcript_grouping::copy().former_member.as_str(), String::as_str);
                    ChatPreview { kind: ChatPreviewKind::Member, text: fill(&copy.member.replace("{name}", name), body) }
                }
                _ => ChatPreview { kind: ChatPreviewKind::You, text: fill(&copy.you, body) },
            },
        };
    }
    match card_kind(newest) {
        Some("picture") => ChatPreview { kind: ChatPreviewKind::Picture, text: copy.picture.clone() },
        Some("surface") => {
            let title = newest
                .card
                .as_ref()
                .and_then(|card| card.get("title"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|title| !title.is_empty());
            ChatPreview {
                kind: ChatPreviewKind::Surface,
                text: title.map(str::to_string).unwrap_or_else(|| copy.surface.clone()),
            }
        }
        Some("question" | "ask" | "plan") => asked(newest),
        // #EXP-1408: the bus's neutral relay of a private chat: its lead only.
        _ if body.starts_with(copy.private_reply_lead.as_str()) => {
            ChatPreview { kind: ChatPreviewKind::Agent, text: copy.private_reply_lead.clone() }
        }
        // #EXP-2067: an agent text reads its PURE prose (Express blocks out).
        _ => {
            let text = plain_line(&crate::chat_express::plain_prose(body));
            let text = if text.is_empty() && crate::chat_express::has_express_block(body) {
                crate::chat_express::CHAT_EXPRESS.copy.block_only.clone()
            } else {
                text
            };
            ChatPreview { kind: ChatPreviewKind::Agent, text }
        }
    }
}

/// Days since 1970-01-01 → (year, month 1-12, day).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The trailing time label (`timeCases`): the viewer's local day by
/// `utc_offset_minutes` — today `HH:mm`, yesterday, a short weekday under
/// 7 days, else `Mon D` (`, YYYY` from another year).
pub fn chat_time_label(at: &str, now: &str, utc_offset_minutes: i32) -> String {
    chat_time_label_ms(ms(Some(at)).unwrap_or(0), ms(Some(now)).unwrap_or(0), utc_offset_minutes)
}

/// #EXP-2973: a row without a message has no time (its creation date read
/// as a message's).
fn row_time(preview: &ChatPreview, at: Option<&str>, now: &str, utc_offset_minutes: i32) -> String {
    match at {
        Some(at) if preview.kind != ChatPreviewKind::Empty => chat_time_label(at, now, utc_offset_minutes),
        _ => String::new(),
    }
}

/// [`chat_time_label`] on epoch milliseconds (#EXP-1943: the call view).
pub fn chat_time_label_ms(at_ms: i64, now_ms: i64, utc_offset_minutes: i32) -> String {
    const DAY: i64 = 86_400_000;
    let copy = &CHATS.copy.time;
    let shift = i64::from(utc_offset_minutes) * 60_000;
    let local = at_ms + shift;
    let today = now_ms + shift;
    let (local_day, today_day) = (local.div_euclid(DAY), today.div_euclid(DAY));
    let diff = today_day - local_day;
    if diff <= 0 {
        let minutes = local.rem_euclid(DAY) / 60_000;
        return format!("{:02}:{:02}", minutes / 60, minutes % 60);
    }
    if diff == 1 {
        return copy.yesterday.clone();
    }
    if diff < 7 {
        // 1970-01-01 was a Thursday: Monday-first index.
        let monday_first = (local_day + 3).rem_euclid(7) as usize;
        return copy.weekdays_short[monday_first].clone();
    }
    let (year, month, day) = civil_from_days(local_day);
    let (now_year, _, _) = civil_from_days(today_day);
    let date = format!("{} {day}", copy.months_short[month as usize - 1]);
    if year == now_year {
        date
    } else {
        format!("{date}, {year}")
    }
}

/// Agent messages of `root_id`'s own conversation (event cards excluded)
/// newer than the viewer's read of it.
pub fn unread_count(root_id: &str, messages: &[&MessageRow], reads: &[&SessionReadRow]) -> usize {
    let read = reads
        .iter()
        .filter(|read| read.session_id == root_id)
        .filter_map(|read| ms(read.read_at.as_deref()))
        .max()
        .unwrap_or(-1);
    messages
        .iter()
        .filter(|m| {
            m.session_id == root_id
                && is_author(m, "agent")
                && card_kind(m) != Some("event")
                && ms(m.created_at.as_deref()).unwrap_or(0) > read
        })
        .count()
}

/// [`chat_list`]'s input.
#[derive(Debug, Clone, Copy)]
pub struct ChatListInput<'a> {
    pub groups: &'a [ChatsListGroup],
    pub messages: &'a [&'a MessageRow],
    pub reads: &'a [&'a SessionReadRow],
    /// The ROOT's PR states by session id (absent = none).
    pub pr_states: &'a HashMap<String, Vec<String>>,
    /// `chat_row_word` by session id (absent = none).
    pub words: &'a HashMap<String, ChatRowWord>,
    /// #EXP-1388: the chats (`List`) or the Archived page.
    pub view: ChatListView,
    pub now: &'a str,
    pub utc_offset_minutes: i32,
    /// #EXP-1399 review: the viewer's synced session ids (`chat_preview`).
    pub visible_session_ids: Option<&'a HashSet<&'a str>>,
    /// #EXP-1990: the viewer and the members' names (`chat_preview`).
    pub me: Option<&'a str>,
    pub members: Option<&'a HashMap<String, String>>,
}

/// The Chats list (`listCases`): the ROOT rows of `partition_chats`
/// (active team) flattened and sorted by activity desc (ties by id), each
/// with its lead, preview, time and unread count.
pub fn chat_list(input: ChatListInput<'_>) -> ChatList {
    // One pass over the messages: each root reads only its own.
    let mut by_session: HashMap<&str, Vec<&MessageRow>> = HashMap::new();
    for message in input.messages {
        by_session.entry(message.session_id.as_str()).or_default().push(message);
    }
    let none: Vec<&MessageRow> = Vec::new();
    // #PERF-29: and each root's reads, grouped once (never every read per row).
    let mut reads_by_session: HashMap<&str, Vec<&SessionReadRow>> = HashMap::new();
    for read in input.reads {
        reads_by_session.entry(read.session_id.as_str()).or_default().push(read);
    }
    let no_reads: Vec<&SessionReadRow> = Vec::new();
    let archived_ids = archived_ids(input.reads);
    let is_archived = |row: &ChatRow| !row.needs_you && archived_ids.contains(row.session_id.as_str());
    let want_archived = input.view == ChatListView::Archived;
    let mut rows: Vec<ChatRow> = input
        .groups
        .iter()
        .flat_map(|group| group.rows.iter().filter(|row| row.depth == 0).map(move |row| (row, group.key)))
        .map(|(row, group)| {
            let own = by_session.get(row.session_id.as_str()).unwrap_or(&none);
            let pr_states: &[String] = input.pr_states.get(&row.session_id).map_or(&[], Vec::as_slice);
            let mark = chat_row_mark_state(row.needs_you, row.busy);
            let dim = mark == SessionState::Idle
                && !pr_states.is_empty()
                && pr_states.iter().all(|state| state == "merged");
            let lead = match mark {
                SessionState::NeedsYou => ChatLead::NeedsYou,
                SessionState::Working => ChatLead::Working,
                _ => match chat_row_lead_pr(pr_states.iter().map(String::as_str)) {
                    Some(PrLead::Open) => ChatLead::Open,
                    Some(PrLead::Merged) => ChatLead::Merged,
                    None => ChatLead::Waiting,
                },
            };
            let preview = chat_preview(&row.session_id, own, row.needs_you, row.busy, input.visible_session_ids, input.me, input.members);
            ChatRow {
                session_id: row.session_id.clone(),
                team_id: row.team_id.clone(),
                title: row.title.clone(),
                device_id: row.device_id.clone(),
                group,
                lead,
                time: row_time(&preview, Some(&row.activity_at), input.now, input.utc_offset_minutes),
                preview,
                activity_at: row.activity_at.clone(),
                unread_count: unread_count(
                    &row.session_id,
                    own,
                    reads_by_session.get(row.session_id.as_str()).unwrap_or(&no_reads),
                ),
                needs_you: row.needs_you,
                busy: row.busy,
                word: input.words.get(&row.session_id).copied(),
                waiting: row.waiting.clone(),
                wall: row.wall.clone(),
                dim,
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        ms(Some(&b.activity_at))
            .unwrap_or(0)
            .cmp(&ms(Some(&a.activity_at)).unwrap_or(0))
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    let archived = rows.iter().filter(|row| is_archived(row)).count();
    ChatList { rows: rows.into_iter().filter(|row| is_archived(row) == want_archived).collect(), archived }
}

/// S-3: an agent row pinned on top of the Chats list (`agentRowCases`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentChatRow {
    pub agent_id: String,
    /// The viewer's conversation with the agent; None = none yet.
    pub session_id: Option<String>,
    pub name: String,
    pub icon: String,
    pub color: String,
    /// The viewer's Assistant: the brand mark instead of icon/color.
    pub assistant: bool,
    pub preview: ChatPreview,
    /// [`chat_time_label`] of `activity_at`; empty without a conversation.
    pub time: String,
    /// The newest person/agent message of the conversation, else its
    /// creation; None without one.
    pub activity_at: Option<String>,
    pub unread_count: usize,
    pub needs_you: bool,
    pub busy: bool,
}

/// [`agent_chat_rows`]' input.
#[derive(Debug, Clone, Copy)]
pub struct AgentChatRowsInput<'a> {
    /// `list_agents` rows, in that order.
    pub agents: &'a [AgentRow],
    pub sessions: &'a [&'a SessionRow],
    pub messages: &'a [&'a MessageRow],
    pub reads: &'a [&'a SessionReadRow],
    pub me: Option<&'a str>,
    /// #EXP-1990: the members' names (`chat_preview`).
    pub members: Option<&'a HashMap<String, String>>,
    pub view: ChatListView,
    pub now: &'a str,
    pub utc_offset_minutes: i32,
}

/// S-3 (TS `agentChatRows`): the Chats list's pinned AGENTS section: one row
/// per `list_agents` row (that order); none on the Archived page.
pub fn agent_chat_rows(input: AgentChatRowsInput<'_>) -> Vec<AgentChatRow> {
    if input.view == ChatListView::Archived {
        return Vec::new();
    }
    input
        .agents
        .iter()
        .map(|agent| {
            // #EXP-1990: THE agent's chat (`agent_chat_of`): its group chat,
            // else the viewer's own conversation.
            let conversation = crate::agent_settings::agent_chat_of(
                &agent.agent_id,
                agent.group_chat_id.as_deref(),
                input.sessions.iter().copied(),
                input.me,
            );
            let id = conversation.map(|session| session.id.clone());
            let newest = id.as_deref().and_then(|id| {
                input
                    .messages
                    .iter()
                    .filter(|m| m.session_id == id && (is_author(m, "user") || is_author(m, "agent")))
                    .filter_map(|m| m.created_at.as_deref().map(|at| (ms(Some(at)).unwrap_or(0), at)))
                    .fold(None::<(i64, &str)>, |best, (at_ms, at)| match best {
                        Some((best_ms, _)) if best_ms >= at_ms => best,
                        _ => Some((at_ms, at)),
                    })
                    .map(|(_, at)| at.to_string())
            });
            let activity_at = newest.or_else(|| conversation.and_then(|session| session.created_at.clone()));
            let preview = match id.as_deref() {
                Some(id) => chat_preview(id, input.messages, agent.needs_you, agent.busy, None, input.me, input.members),
                None => ChatPreview { kind: ChatPreviewKind::Empty, text: CHATS.copy.preview.empty.clone() },
            };
            AgentChatRow {
                agent_id: agent.agent_id.clone(),
                session_id: id.clone(),
                name: agent.name.clone(),
                icon: agent.icon.clone(),
                color: agent.color.clone(),
                assistant: agent.assistant,
                time: row_time(&preview, activity_at.as_deref(), input.now, input.utc_offset_minutes),
                preview,
                activity_at,
                unread_count: id.as_deref().map_or(0, |id| unread_count(id, input.messages, input.reads)),
                needs_you: agent.needs_you,
                busy: agent.busy,
            }
        })
        .collect()
}

/// #EXP-1733: an APP row of the Chats list (`appRowCases`), between the
/// Agents and the root sessions: drawn like an agent row with the app's
/// glyph in the disc; never selectable. A tap opens the app's chat (its
/// editor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppChatRow {
    pub app_id: String,
    pub slug: String,
    /// The viewer's session with the app; None = none yet.
    pub session_id: Option<String>,
    pub name: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub preview: ChatPreview,
    /// [`chat_time_label`] of `activity_at`; empty without a session.
    pub time: String,
    /// The newest person/agent message of the session, else its creation;
    /// None without one.
    pub activity_at: Option<String>,
    pub unread_count: usize,
    pub needs_you: bool,
    pub busy: bool,
}

/// [`app_chat_rows`]' input.
#[derive(Debug, Clone, Copy)]
pub struct AppChatRowsInput<'a> {
    /// The team's LIVE apps (any order: sorted here).
    pub apps: &'a [&'a AppRow],
    pub sessions: &'a [&'a SessionRow],
    pub messages: &'a [&'a MessageRow],
    pub reads: &'a [&'a SessionReadRow],
    pub me: Option<&'a str>,
    /// #EXP-1990: the members' names (`chat_preview`).
    pub members: Option<&'a HashMap<String, String>>,
    pub view: ChatListView,
    pub now: &'a str,
    pub utc_offset_minutes: i32,
}

/// #EXP-1733 (TS `appChatRows`): the Chats list's APPS section: one row per
/// live team app in [`crate::apps::sort_apps`] order, its preview / time /
/// unread from the viewer's session with the app (the root with `app_id`
/// and `user_id == me`); needs you / busy = that root's `session_asks` /
/// `busy`. None on the Archived page.
pub fn app_chat_rows(input: AppChatRowsInput<'_>) -> Vec<AppChatRow> {
    if input.view == ChatListView::Archived {
        return Vec::new();
    }
    let mut apps: Vec<&AppRow> = input.apps.to_vec();
    crate::apps::sort_apps(&mut apps);
    apps.into_iter()
        .map(|app| {
            let session = input.me.and_then(|me| {
                input.sessions.iter().copied().find(|session| {
                    session.parent_id.as_deref().is_none_or(str::is_empty)
                        && session.app_id.as_deref() == Some(app.id.as_str())
                        && session.user_id.as_deref() == Some(me)
                })
            });
            let id = session.map(|session| session.id.clone());
            let needs_you = session.is_some_and(crate::session_tree::session_asks);
            let busy = session.is_some_and(|session| session.busy);
            let newest = id.as_deref().and_then(|id| {
                input
                    .messages
                    .iter()
                    .filter(|m| m.session_id == id && (is_author(m, "user") || is_author(m, "agent")))
                    .filter_map(|m| m.created_at.as_deref().map(|at| (ms(Some(at)).unwrap_or(0), at)))
                    .fold(None::<(i64, &str)>, |best, (at_ms, at)| match best {
                        Some((best_ms, _)) if best_ms >= at_ms => best,
                        _ => Some((at_ms, at)),
                    })
                    .map(|(_, at)| at.to_string())
            });
            let activity_at = newest.or_else(|| session.and_then(|session| session.created_at.clone()));
            let preview = match id.as_deref() {
                Some(id) => chat_preview(id, input.messages, needs_you, busy, None, input.me, input.members),
                None => ChatPreview { kind: ChatPreviewKind::Empty, text: CHATS.copy.preview.empty.clone() },
            };
            AppChatRow {
                app_id: app.id.clone(),
                slug: app.slug.clone(),
                session_id: id.clone(),
                name: app.name.clone(),
                icon: app.icon.clone(),
                color: app.color.clone(),
                time: row_time(&preview, activity_at.as_deref(), input.now, input.utc_offset_minutes),
                preview,
                activity_at,
                unread_count: id.as_deref().map_or(0, |id| unread_count(id, input.messages, input.reads)),
                needs_you,
                busy,
            }
        })
        .collect()
}

/// The roots the viewer archived (a read with `archived_at`).
fn archived_ids<'a>(reads: &[&'a SessionReadRow]) -> std::collections::HashSet<&'a str> {
    reads
        .iter()
        .filter(|read| read.archived_at.as_deref().is_some_and(|at| !at.is_empty()))
        .map(|read| read.session_id.as_str())
        .collect()
}

/// #EDE-98 (`marksCases`): a chat's title glyphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatMark {
    /// A shared (team) chat: `ui-team`.
    #[serde(rename = "ui-team")]
    Team,
    /// The tree has no key (the root's `seal_epoch` null): `ui-unencrypted`.
    #[serde(rename = "ui-unencrypted")]
    Unencrypted,
}

impl ChatMark {
    /// The mark's icon concept.
    pub fn concept(self) -> &'static str {
        match self {
            Self::Team => "ui-team",
            Self::Unencrypted => "ui-unencrypted",
        }
    }

    /// The accessible label (`copy.marks`).
    pub fn label(self) -> &'static str {
        match self {
            Self::Team => &CHATS.copy.marks.team,
            Self::Unencrypted => &CHATS.copy.marks.unencrypted,
        }
    }

    /// The test id (`testIds.chatMark*`).
    pub fn test_id(self) -> &'static str {
        match self {
            Self::Team => &CHATS.test_ids.chat_mark_team,
            Self::Unencrypted => &CHATS.test_ids.chat_mark_unencrypted,
        }
    }
}

/// #EDE-98 (`marksCases`): the team icon when the root is shared, then the
/// open lock when the tree has no key. Private + encrypted = none.
pub fn chat_marks(shared: bool, seal_epoch: Option<i64>) -> Vec<ChatMark> {
    let mut marks = Vec::new();
    if shared {
        marks.push(ChatMark::Team);
    }
    if seal_epoch.is_none() {
        marks.push(ChatMark::Unencrypted);
    }
    marks
}

/// #EXP-1388 (`dotCases`): the Chats nav dot = an unread depth-0 row whose
/// root is not archived (a row that needs you counts anyway).
pub fn chats_unread(groups: &[ChatsListGroup], reads: &[&SessionReadRow]) -> bool {
    let archived = archived_ids(reads);
    groups.iter().any(|group| {
        group
            .rows
            .iter()
            .any(|row| row.depth == 0 && row.unread && (row.needs_you || !archived.contains(row.session_id.as_str())))
    })
}

/// #FEED-191: a chat list section (`sectionCases`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatSectionKey {
    NeedsYou,
    Working,
    Unread,
    Chats,
}

impl ChatSectionKey {
    pub const ALL: [ChatSectionKey; 4] = [Self::NeedsYou, Self::Working, Self::Unread, Self::Chats];

    /// The header (`copy.sections`).
    pub fn title(self) -> &'static str {
        let copy = &CHATS.copy.sections;
        match self {
            Self::NeedsYou => &copy.needs_you,
            Self::Working => &copy.working,
            Self::Unread => &copy.unread,
            Self::Chats => &copy.chats,
        }
    }
}

/// #FEED-191: one section of the list.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct ChatSection {
    pub key: ChatSectionKey,
    pub rows: Vec<ChatRow>,
}

/// #FEED-191: `chat_list`'s rows grouped: needs you, working, unread, the rest
/// by activity; empty sections absent.
pub fn chat_sections(rows: &[ChatRow]) -> Vec<ChatSection> {
    let key_of = |row: &ChatRow| match row.group {
        ChatsListKey::NeedsYou => ChatSectionKey::NeedsYou,
        ChatsListKey::Running => ChatSectionKey::Working,
        ChatsListKey::Recent if row.unread_count > 0 => ChatSectionKey::Unread,
        ChatsListKey::Recent => ChatSectionKey::Chats,
    };
    ChatSectionKey::ALL
        .into_iter()
        .filter_map(|key| {
            let own: Vec<ChatRow> = rows.iter().filter(|row| key_of(row) == key).cloned().collect();
            (!own.is_empty()).then_some(ChatSection { key, rows: own })
        })
        .collect()
}

/// #EXP-1388: a selection bar action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChatSelectionAction {
    MarkRead,
    MarkUnread,
    Archive,
    Unarchive,
    Delete,
}

impl ChatSelectionAction {
    /// The fixture key.
    pub fn key(self) -> &'static str {
        match self {
            Self::MarkRead => "markRead",
            Self::MarkUnread => "markUnread",
            Self::Archive => "archive",
            Self::Unarchive => "unarchive",
            Self::Delete => "delete",
        }
    }

    pub fn label(self) -> &'static str {
        let copy = &CHATS.copy.selection;
        match self {
            Self::MarkRead => &copy.mark_read,
            Self::MarkUnread => &copy.mark_unread,
            Self::Archive => &copy.archive,
            Self::Unarchive => &copy.unarchive,
            Self::Delete => &copy.delete,
        }
    }

    /// The icon concept.
    pub fn icon(self) -> &'static str {
        match self {
            Self::MarkRead => "ui-mark-read",
            Self::MarkUnread => "ui-mark-unread",
            Self::Archive => "ui-archive",
            Self::Unarchive => "ui-unarchive",
            Self::Delete => "ui-delete",
        }
    }

    pub fn destructive(self) -> bool {
        matches!(self, Self::Delete)
    }
}

/// #EXP-1388: one selected chat as the bar reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSelectionRow {
    pub session_id: String,
    pub root_status: String,
    pub unread_count: usize,
    pub can_steer: bool,
    pub can_delete: bool,
}

/// #EXP-1388 (`selectionCases`): the bar's actions in order, each with the
/// chats it acts on (selection order): Mark read when any chat is unread,
/// else Mark unread (all); Archive in the list, Unarchive on the Archived
/// page (all); Delete only when the viewer may steer and delete every one
/// (all). S-3: no Stop.
pub fn chat_selection_actions(rows: &[ChatSelectionRow], view: ChatListView) -> Vec<(ChatSelectionAction, Vec<String>)> {
    if rows.is_empty() {
        return Vec::new();
    }
    let ids = |list: &mut dyn Iterator<Item = &ChatSelectionRow>| list.map(|row| row.session_id.clone()).collect::<Vec<_>>();
    let read = if rows.iter().any(|row| row.unread_count > 0) {
        ChatSelectionAction::MarkRead
    } else {
        ChatSelectionAction::MarkUnread
    };
    let archive = match view {
        ChatListView::Archived => ChatSelectionAction::Unarchive,
        ChatListView::List => ChatSelectionAction::Archive,
    };
    let mut out = vec![(read, ids(&mut rows.iter())), (archive, ids(&mut rows.iter()))];
    if rows.iter().all(|row| row.can_steer && row.can_delete) {
        out.push((ChatSelectionAction::Delete, ids(&mut rows.iter())));
    }
    out
}

/// #EXP-2666: one listed row as Mark all read reads it: its conversation
/// (none = an agent / app row without one) and its unread count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMarkAllRow<'a> {
    pub session_id: Option<&'a str>,
    pub unread_count: usize,
}

/// #EXP-2666 (`markAllCases`): the Chats page's Mark all read: the
/// conversations of every listed row (chat rows, then agent and app rows)
/// with unread replies, each once, in list order; none on the Archived page.
/// Empty = no header button.
pub fn chats_mark_all_read(rows: &[ChatMarkAllRow<'_>], view: ChatListView) -> Vec<String> {
    if view == ChatListView::Archived {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for row in rows {
        if let Some(id) = row.session_id.filter(|_| row.unread_count > 0) {
            if !out.iter().any(|seen| seen == id) {
                out.push(id.to_string());
            }
        }
    }
    out
}

/// #EXP-1388 (`rangeCases`): a shift-click's range: the ids between the
/// anchor and the target in list order, both included; a missing anchor =
/// the target alone; a target not in the list = nothing.
pub fn chat_selection_range(order: &[String], anchor: Option<&str>, target: &str) -> Vec<String> {
    let Some(to) = order.iter().position(|id| id == target) else {
        return Vec::new();
    };
    let Some(from) = anchor.and_then(|anchor| order.iter().position(|id| id == anchor)) else {
        return vec![target.to_string()];
    };
    order[from.min(to)..=from.max(to)].to_vec()
}

/// #EXP-1388: the (multi-)delete confirm's title.
pub fn chat_delete_title(count: usize) -> String {
    if count == 1 {
        CHATS.copy.confirm_delete.title.clone()
    } else {
        CHATS.copy.selection.confirm_delete_many.replace("{n}", &count.to_string())
    }
}

/// #EXP-1388: the selection bar's failure toast: `selectionPartial` when
/// SOME of the `total` chats failed, else `selectionFailed`.
pub fn chat_selection_failed_title(failed: usize, total: usize) -> String {
    if failed > 0 && failed < total {
        CHATS.copy.toasts.selection_partial.replace("{n}", &failed.to_string()).replace("{m}", &total.to_string())
    } else {
        CHATS.copy.toasts.selection_failed.clone()
    }
}

/// #EXP-1388: `copy.selection.count` = the bare number (`{n}`), the issue
/// bulk bar's count (owner on #1283).
pub fn chat_selection_count(count: usize) -> String {
    CHATS.copy.selection.count.replace("{n}", &count.to_string())
}

/// #EXP-1836 (`shell.boardChips`, `boardMineCases`, the twin of TS
/// `boardMineIssues`): the board's My issues = the issues whose board is
/// `board_id` and whose assignee is the viewer `me`, input order kept; no
/// viewer = none. `fields` reads an issue's (board id, assignee id).
pub fn board_mine_issues<T>(
    issues: impl IntoIterator<Item = T>,
    board_id: &str,
    me: Option<&str>,
    fields: impl Fn(&T) -> (&str, Option<&str>),
) -> Vec<T> {
    let Some(me) = me.filter(|me| !me.is_empty()) else {
        return Vec::new();
    };
    issues
        .into_iter()
        .filter(|issue| {
            let (issue_board, assignee) = fields(issue);
            issue_board == board_id && assignee == Some(me)
        })
        .collect()
}

/// WINDOW (#EXP-1380, review of #1218; `windowCases`, the twin of TS
/// `transcriptWindowStart`): the index of a chat's first painted row of
/// `row_count`. The newest `transcript.window` rows, or from `pinned_start`
/// once the first paint fixed it (arrivals append, never re-slide; a shrink
/// only grows the window); reached up to the oldest WAITING plan / question
/// / ask card (`waiting_indexes`, out-of-range ones ignored) so it is never
/// cut off; then `loaded_steps` × `transcript.windowStep` earlier (one
/// `Load earlier` press = one step). Reopening = (`None`, 0) again.
pub fn transcript_window_start(
    row_count: usize,
    waiting_indexes: &[usize],
    pinned_start: Option<usize>,
    loaded_steps: usize,
) -> usize {
    let spec = &CHATS.transcript;
    let tail = row_count.saturating_sub(spec.window);
    let base = pinned_start.map_or(tail, |pinned| pinned.min(tail));
    let base = waiting_indexes.iter().copied().filter(|&index| index < row_count).fold(base, usize::min);
    base.saturating_sub(loaded_steps.saturating_mul(spec.window_step))
}

// ── #EXP-2520 FOLLOW (`followCases`, the twin of TS `transcriptFollow`) ──

/// What moves a bottom-anchored feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FollowEvent {
    /// New rows arrived (`added` of them).
    Rows,
    /// A row streams or grows.
    Grow,
    /// Content above the viewport grows.
    Above,
    ScrollUp,
    ScrollDown,
    /// The reader's own send.
    Send,
    /// The jump circle pressed.
    Jump,
    /// A deep link's hold starts.
    Hold,
}

/// The FOLLOW rule's input: `distance` = px between the viewport's bottom
/// and the content's end before this event's content lays out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FollowInput {
    pub distance: f32,
    /// The jump circle's threshold (`None` = `transcript.followSlack`).
    pub slack: Option<f32>,
    pub event: FollowEvent,
    /// A deep link's hold is pending.
    pub held: bool,
    /// Rows landed off the tail so far.
    pub unseen: u32,
    /// Rows a `Rows` event brought (`None` = 1).
    pub added: Option<u32>,
}

/// The FOLLOW rule's output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FollowDecision {
    /// Scroll to the bottom; false = keep the reading position.
    pub follow: bool,
    /// THE jump-to-bottom circle shows.
    pub jump: bool,
    /// The new-messages hint shows.
    pub hint: bool,
    /// The hint's count (capped at `transcript.hintMax`).
    pub unseen: u32,
}

/// #EXP-2520 FOLLOW: follow only within the jump circle's threshold of the
/// bottom; anywhere else the reading position never moves and new rows
/// count into the hint; the reader's send and the circle always follow.
pub fn transcript_follow(input: &FollowInput) -> FollowDecision {
    let spec = &CHATS.transcript;
    let decide = |follow: bool, count: u32| {
        let unseen = if follow { 0 } else { count.min(spec.hint_max) };
        FollowDecision { follow, jump: !follow, hint: !follow && unseen > 0, unseen }
    };
    if matches!(input.event, FollowEvent::Send | FollowEvent::Jump) {
        return decide(true, 0);
    }
    let added = if input.event == FollowEvent::Rows { input.added.unwrap_or(1) } else { 0 };
    let count = input.unseen.saturating_add(added);
    if input.event == FollowEvent::Hold || input.held {
        return decide(false, count);
    }
    decide(input.distance <= input.slack.unwrap_or(spec.follow_slack), count)
}

// ── #EXP-1380 / chat e4a04d22: the list's per-conversation DIGEST ────────
// The lists never read a transcript: the server keeps, on each conversation
// row (`conversations.digest`, trigger-written), exactly the messages the
// list's rules read; [`digest_messages`] turns it back into the keyed
// [`MessageRow`]s those rules take (`digestCases`, the twin of TS
// `digestMessages`).

/// One message a digest keeps (TS `DigestMessage`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DigestMessage {
    pub id: String,
    #[serde(default)]
    pub author_kind: String,
    #[serde(default)]
    pub author_session_id: Option<String>,
    /// #EXP-1990: a PERSON's message names its author (`chat_preview`);
    /// absent on an agent's message and on an older digest.
    #[serde(default)]
    pub author_id: Option<String>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub card: Option<Value>,
    #[serde(default)]
    pub answered_at: Option<String>,
    #[serde(default)]
    pub created_at: String,
    /// EXP-1459: stamped by `sync::sealed` when it opened (or could not
    /// open) this message's sealed body/card; never on the wire.
    #[serde(default, rename = "_seal")]
    pub seal: Option<crate::sealed::SealState>,
    /// #EXP-2547: the phones' DAO stamps a slot it could not open with its
    /// reason (`noKey` | `unreadable`, Android `SealedContent.digest`); any
    /// value = locked ([`SealState::from_status`](crate::sealed::SealState::from_status)).
    #[serde(default)]
    pub locked: Option<String>,
}

/// `conversations.digest` (TS `ConversationDigest`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationDigest {
    #[serde(default)]
    pub first: Option<DigestMessage>,
    #[serde(default)]
    pub preview: Option<DigestMessage>,
    #[serde(default)]
    pub waiting: Option<DigestMessage>,
    /// #FEED-191: EVERY waiting question / plan / ask (Needs you lists each),
    /// newest first, at most 20; absent on an older digest (= empty).
    #[serde(default)]
    pub waits: Vec<DigestMessage>,
    #[serde(default)]
    pub agent_at: Option<String>,
    #[serde(default)]
    pub agent_times: Vec<String>,
}

impl ConversationDigest {
    /// The synced jsonb cell; anything that is not a digest object = none.
    pub fn decode(value: Option<&Value>) -> Option<Self> {
        // #LOGS-11: read in place (a clone of every digest per list derive).
        value.filter(|value| value.is_object()).and_then(|value| Self::deserialize(value).ok())
    }
}

/// A digest back as the messages the list's rules read, keyed to
/// `session_id` (`conversation_id` stays empty): its messages once each,
/// one bodiless agent message per kept agent time (the one a kept message
/// already stands for skipped, times compared as instants) and the newest
/// agent time as an `event` card.
pub fn digest_messages(session_id: &str, digest: Option<&ConversationDigest>) -> Vec<MessageRow> {
    let Some(digest) = digest else {
        return Vec::new();
    };
    let at = |iso: &str| ms(Some(iso)).unwrap_or(0);
    let bare = |id: String, created_at: &str, card: Option<Value>| MessageRow {
        id,
        session_id: session_id.to_string(),
        author_kind: Some("agent".to_string()),
        body: Some(String::new()),
        card,
        created_at: Some(created_at.to_string()),
        ..MessageRow::default()
    };
    let mut out: Vec<MessageRow> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    // Kept agent messages by instant (a multiset: two may share a time).
    let mut counted: HashMap<i64, usize> = HashMap::new();
    let kept = [&digest.first, &digest.preview, &digest.waiting].into_iter().flatten().chain(digest.waits.iter());
    for message in kept {
        if seen.contains(&message.id.as_str()) {
            continue;
        }
        seen.push(&message.id);
        out.push(MessageRow {
            id: message.id.clone(),
            session_id: session_id.to_string(),
            author_kind: Some(message.author_kind.clone()),
            author_id: message.author_id.clone(),
            author_session_id: message.author_session_id.clone(),
            body: Some(message.body.clone()),
            card: message.card.clone(),
            answered_at: message.answered_at.clone(),
            created_at: Some(message.created_at.clone()),
            seal: message.seal.or_else(|| message.locked.as_deref().and_then(crate::sealed::SealState::from_status)),
            ..MessageRow::default()
        });
        let event = message.card.as_ref().and_then(|card| card.get("kind")).and_then(Value::as_str) == Some("event");
        if message.author_kind == "agent" && !event {
            *counted.entry(at(&message.created_at)).or_default() += 1;
        }
    }
    for (index, time) in digest.agent_times.iter().enumerate() {
        if let Some(kept) = counted.get_mut(&at(time)).filter(|kept| **kept > 0) {
            *kept -= 1;
            continue;
        }
        out.push(bare(format!("digest:{session_id}:{index}"), time, None));
    }
    if let Some(agent_at) = digest.agent_at.as_deref().filter(|agent_at| !agent_at.is_empty()) {
        out.push(bare(format!("digest:{session_id}:agent"), agent_at, Some(serde_json::json!({ "kind": "event" }))));
    }
    out
}

/// #FEED-239 (`sidebarAgentCases`): the IDE rail's Agents group and
/// Settings › Agents = the agents minus every app's agent (an app's agent
/// is listed under Apps only; the chat list keeps it). `agent_id` reads an
/// agent's id, `app_agents` = every live app's `agent_id`.
pub fn sidebar_agents<'a, T>(
    agents: &'a [T],
    agent_id: impl Fn(&T) -> &str,
    app_agents: impl IntoIterator<Item = Option<&'a str>>,
) -> Vec<&'a T> {
    let owned: std::collections::HashSet<&str> =
        app_agents.into_iter().flatten().filter(|id| !id.is_empty()).collect();
    agents.iter().filter(|agent| !owned.contains(agent_id(agent))).collect()
}

/// #EXP-1837 (`railAgentCases`, TS `railAgents`): the IDE rail's Agents
/// group = [`sidebar_agents`] minus the viewer's Assistant (it is THE FAB
/// there, agent-settings.json `assistant.fab`); Settings › Agents keeps
/// [`sidebar_agents`].
pub fn rail_agents<'a, T>(
    agents: &'a [T],
    agent_id: impl Fn(&T) -> &str,
    is_assistant: impl Fn(&T) -> bool,
    app_agents: impl IntoIterator<Item = Option<&'a str>>,
) -> Vec<&'a T> {
    sidebar_agents(agents, agent_id, app_agents).into_iter().filter(|agent| !is_assistant(agent)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(&crate::whole_fixture("chats.json")).unwrap()
    }

    /// EXP-1459: sealed-content.json `placeholder.previewCases`.
    #[test]
    fn locked_preview_cases_match_the_fixture() {
        let sealed: Value = serde_json::from_str(&crate::whole_fixture("sealed-content.json")).unwrap();
        for case in sealed["placeholder"]["previewCases"].as_array().unwrap() {
            let rows: Vec<MessageRow> = case["messages"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| MessageRow {
                    id: m["id"].as_str().unwrap().into(),
                    session_id: "r".into(),
                    author_kind: m["authorKind"].as_str().map(str::to_string),
                    body: m["body"].as_str().map(str::to_string),
                    card: m.get("card").filter(|c| !c.is_null()).cloned(),
                    created_at: m["createdAt"].as_str().map(str::to_string),
                    seal: match m["locked"].as_str() {
                        Some("noKey") => Some(crate::sealed::SealState::Locked),
                        Some(_) => Some(crate::sealed::SealState::Unreadable),
                        None => None,
                    },
                    ..MessageRow::default()
                })
                .collect();
            let refs: Vec<&MessageRow> = rows.iter().collect();
            let preview = chat_preview("r", &refs, case["needsYou"].as_bool().unwrap(), case["busy"].as_bool().unwrap(), None, None, None);
            assert_eq!(serde_json::to_value(&preview).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn agent_hint_cases_match_the_fixture() {
        let fixture = fixture();
        let hint = &fixture["agentHint"];
        let banner = &CHATS.agent_hint.banner;
        assert_eq!(hint["banner"]["id"].as_str(), Some(banner.id.as_str()));
        assert_eq!(banner.icon, "ui-info");
        assert_eq!(CHATS.agent_hint.sends, "/new");
        assert_eq!(
            Some(CHATS.agent_hint.sends.as_str()),
            AgentMenuEntry::NewConversation.sends(),
            "the banner sends exactly what New conversation sends"
        );
        let cases = hint["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let actual = agent_instructions_changed(
                case["input"]["sessionStamp"].as_str(),
                case["input"]["agentStamp"].as_str(),
            );
            assert_eq!(Some(actual), case["expected"].as_bool(), "{name}");
        }
        // Electric's timestamptz text form compares the same way.
        assert!(agent_instructions_changed(
            Some("2026-10-24 10:00:00.123+00"),
            Some("2026-10-24 10:00:00.456+00")
        ));
    }

    #[test]
    fn spec_parses() {
        assert_eq!(CHATS.copy.title, "Chats");
        assert_eq!(CHATS.surface_card.reply_event, "reply");
        assert_eq!(CHATS.shell.tabs, ["chats", "teams", "assistant", "new", "more"]);
        assert_eq!(CHATS.shell.archived_glyph, 24.);
        assert_eq!(
            (
                CHATS.shell.select_badge,
                CHATS.shell.select_badge_ring,
                CHATS.shell.select_badge_glyph,
                CHATS.shell.select_badge_radius
            ),
            (18., 2., 14., 4.)
        );
    }

    #[test]
    fn menu_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["menuCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let got: Vec<&str> = chat_menu_entries(
                input["rootStatus"].as_str().unwrap(),
                input["canSteer"].as_bool().unwrap(),
                input["canDelete"].as_bool().unwrap(),
            )
            .into_iter()
            .map(ChatMenuEntry::key)
            .collect();
            let want: Vec<&str> = case["expected"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
            assert_eq!(got, want, "{}", case["name"]);
        }
    }

    #[test]
    fn agent_menu_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["agentMenuCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let got: Vec<&str> =
                agent_menu_entries(input["busy"].as_bool().unwrap(), input["isOwner"].as_bool().unwrap())
                    .into_iter()
                    .map(AgentMenuEntry::key)
                    .collect();
            let want: Vec<&str> = case["expected"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
            assert_eq!(got, want, "{}", case["name"]);
        }
        assert_eq!(AgentMenuEntry::Compact.sends(), Some("/compact"));
        assert_eq!(AgentMenuEntry::NewConversation.sends(), Some("/new"));
        assert_eq!(AgentMenuEntry::Settings.sends(), None);
    }

    #[test]
    fn reply_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["replyCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let event = &case["event"];
            let got = surface_reply(event["name"].as_str(), event.get("context"));
            let want = case["expected"]["text"].as_str().map(str::to_string);
            assert_eq!(got, want, "{}", case["name"]);
        }
    }

    #[test]
    fn divider_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["dividerCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let body = case["body"].as_str().unwrap();
            let got = command_divider(body).map(|kind| match kind {
                DividerKind::New => "new",
                DividerKind::Compact => "compact",
            });
            assert_eq!(got, case["expected"].as_str(), "{body:?}");
        }
    }

    #[test]
    fn plain_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["plainCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let text = case["text"].as_str().unwrap();
            assert_eq!(plain_line(text), case["expected"].as_str().unwrap(), "{text:?}");
        }
    }

    #[test]
    fn child_delays_share_the_last_slot() {
        let enter = &CHATS.surface_card.enter;
        assert_eq!(enter.child_delay_ms(0), enter.children.start_after_ms);
        let last = enter.child_delay_ms(enter.children.max_staggered - 1);
        assert_eq!(enter.child_delay_ms(enter.children.max_staggered + 3), last);
    }

    /// A camelCase TS row → the snake_case domain row (top-level keys).
    fn row<T: serde::de::DeserializeOwned>(value: &Value, fallback_id: &str) -> T {
        let mut out = serde_json::Map::new();
        for (key, cell) in value.as_object().expect("row object") {
            let mut snake = String::new();
            for ch in key.chars() {
                if ch.is_ascii_uppercase() {
                    snake.push('_');
                    snake.push(ch.to_ascii_lowercase());
                } else {
                    snake.push(ch);
                }
            }
            out.insert(snake, cell.clone());
        }
        out.entry("id").or_insert_with(|| serde_json::json!(fallback_id));
        serde_json::from_value(Value::Object(out)).expect("fixture row hydrates")
    }

    fn rows<T: serde::de::DeserializeOwned>(value: &Value) -> Vec<T> {
        value
            .as_array()
            .map(|items| items.iter().enumerate().map(|(i, item)| row(item, &format!("row-{i}"))).collect())
            .unwrap_or_default()
    }

    /// A fixture `TreeMessage` is already keyed (its `sessionId`).
    fn messages(value: &Value) -> Vec<MessageRow> {
        value
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let mut item = item.clone();
                        let session_id = item["sessionId"].as_str().unwrap_or_default().to_string();
                        item.as_object_mut()
                            .unwrap()
                            .entry("conversationId")
                            .or_insert_with(|| serde_json::json!(format!("c-{session_id}")));
                        let mut message: MessageRow = row(&item, &format!("m-{i}"));
                        message.session_id = session_id;
                        message
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn preview_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["previewCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let all = messages(&input["messages"]);
            let refs: Vec<&MessageRow> = all.iter().collect();
            let visible: Option<HashSet<&str>> = input["visibleSessionIds"]
                .as_array()
                .map(|ids| ids.iter().filter_map(Value::as_str).collect());
            let members: Option<HashMap<String, String>> = serde_json::from_value(input["members"].clone()).ok();
            let got = chat_preview(
                input["rootId"].as_str().unwrap(),
                &refs,
                input["needsYou"].as_bool().unwrap(),
                input["busy"].as_bool().unwrap(),
                visible.as_ref(),
                input["me"].as_str(),
                members.as_ref(),
            );
            assert_eq!(serde_json::to_value(got).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    /// #EXP-2067 / #EXP-2547: chat-express.json `previewCases` (an agent
    /// text's pure prose, an action row's body or marker).
    #[test]
    fn express_preview_cases_match_the_fixture() {
        let fixture = crate::chat_express::fixture();
        let cases = fixture["previewCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let message = MessageRow {
                id: "m1".into(),
                session_id: "s1".into(),
                author_kind: case["authorKind"].as_str().map(str::to_string),
                body: case["body"].as_str().map(str::to_string),
                card: case.get("card").cloned(),
                created_at: Some("2026-11-23T10:00:00Z".into()),
                ..MessageRow::default()
            };
            let got = chat_preview("s1", &[&message], false, false, None, None, None);
            assert_eq!(serde_json::to_value(got).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn time_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["timeCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let got = chat_time_label(
                case["at"].as_str().unwrap(),
                case["now"].as_str().unwrap(),
                case["utcOffsetMinutes"].as_i64().unwrap() as i32,
            );
            assert_eq!(got, case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn list_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["listCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let groups: Vec<ChatsListGroup> = serde_json::from_value(input["groups"].clone()).unwrap();
            let all = messages(&input["messages"]);
            let refs: Vec<&MessageRow> = all.iter().collect();
            let reads: Vec<SessionReadRow> = rows(&input["reads"]);
            let read_refs: Vec<&SessionReadRow> = reads.iter().collect();
            let pr_states: HashMap<String, Vec<String>> =
                serde_json::from_value(input["prStates"].clone()).unwrap_or_default();
            let words: HashMap<String, ChatRowWord> =
                serde_json::from_value(input["words"].clone()).unwrap_or_default();
            let view = match input["view"].as_str() {
                Some("archived") => ChatListView::Archived,
                _ => ChatListView::List,
            };
            let got = chat_list(ChatListInput {
                groups: &groups,
                messages: &refs,
                reads: &read_refs,
                pr_states: &pr_states,
                words: &words,
                view,
                now: input["now"].as_str().unwrap(),
                utc_offset_minutes: input["utcOffsetMinutes"].as_i64().unwrap() as i32,
                visible_session_ids: None,
                me: input["me"].as_str(),
                members: None,
            });
            assert_eq!(serde_json::to_value(&got).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn mark_all_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["markAllCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let rows: Vec<ChatMarkAllRow<'_>> = input["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| ChatMarkAllRow {
                    session_id: row["sessionId"].as_str(),
                    unread_count: row["unreadCount"].as_u64().unwrap() as usize,
                })
                .collect();
            let view = match input["view"].as_str() {
                Some("archived") => ChatListView::Archived,
                _ => ChatListView::List,
            };
            let got = serde_json::to_value(chats_mark_all_read(&rows, view)).unwrap();
            assert_eq!(got, case["expected"], "{}", case["name"]);
        }
        assert_eq!(CHATS.copy.selection.mark_all_read, "Mark all read");
    }

    #[test]
    fn selection_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["selectionCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let rows: Vec<ChatSelectionRow> = input["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| ChatSelectionRow {
                    session_id: row["sessionId"].as_str().unwrap().to_string(),
                    root_status: row["rootStatus"].as_str().unwrap().to_string(),
                    unread_count: row["unreadCount"].as_u64().unwrap() as usize,
                    can_steer: row["canSteer"].as_bool().unwrap(),
                    can_delete: row["canDelete"].as_bool().unwrap(),
                })
                .collect();
            let view = match input["view"].as_str() {
                Some("archived") => ChatListView::Archived,
                _ => ChatListView::List,
            };
            let got: Vec<Value> = chat_selection_actions(&rows, view)
                .into_iter()
                .map(|(action, ids)| serde_json::json!({ "action": action.key(), "sessionIds": ids }))
                .collect();
            assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
        }
        assert_eq!(chat_delete_title(1), CHATS.copy.confirm_delete.title);
        assert_eq!(chat_delete_title(3), "Delete 3 chats?");
        assert_eq!(chat_selection_failed_title(2, 5), "2 of 5 chats couldn't be updated");
        assert_eq!(chat_selection_failed_title(5, 5), CHATS.copy.toasts.selection_failed);
        assert_eq!(CHATS.copy.stop_turn.failed, "Couldn't stop the turn");
        assert_eq!(CHATS.copy.stop_turn.not_delivered, "The device didn't get the stop");
        // The bare number, like the issue bar's count (owner on #1283).
        assert_eq!(chat_selection_count(2), "2");
    }

    #[test]
    fn range_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["rangeCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let order: Vec<String> = serde_json::from_value(case["order"].clone()).unwrap();
            let got = chat_selection_range(&order, case["anchor"].as_str(), case["target"].as_str().unwrap());
            let want: Vec<String> = serde_json::from_value(case["expected"].clone()).unwrap();
            assert_eq!(got, want, "{}", case["name"]);
        }
    }

    #[test]
    fn chat_sections_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["sectionCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let rows: Vec<ChatRow> = case["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| ChatRow {
                    session_id: row["sessionId"].as_str().unwrap().into(),
                    team_id: String::new(),
                    title: String::new(),
                    device_id: None,
                    group: serde_json::from_value(row["group"].clone()).unwrap(),
                    lead: ChatLead::Waiting,
                    preview: ChatPreview { kind: ChatPreviewKind::Empty, text: String::new() },
                    activity_at: String::new(),
                    time: String::new(),
                    unread_count: row["unreadCount"].as_u64().unwrap() as usize,
                    needs_you: false,
                    busy: false,
                    word: None,
                    waiting: None,
                    wall: None,
                    dim: false,
                })
                .collect();
            let actual: Vec<Value> = chat_sections(&rows)
                .iter()
                .map(|section| {
                    let ids: Vec<&str> = section.rows.iter().map(|row| row.session_id.as_str()).collect();
                    serde_json::json!({ "key": section.key, "ids": ids })
                })
                .collect();
            assert_eq!(Value::Array(actual), case["expected"], "{}", case["name"]);
        }
        let copy = &fixture["copy"]["sections"];
        for key in ChatSectionKey::ALL {
            let wire = serde_json::to_value(key).unwrap();
            assert_eq!(key.title(), copy[wire.as_str().unwrap()].as_str().unwrap());
        }
    }

    #[test]
    fn marks_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["marksCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let marks = chat_marks(input["shared"].as_bool().unwrap(), input["sealEpoch"].as_i64());
            let expected: Vec<ChatMark> = serde_json::from_value(case["expected"].clone()).unwrap();
            assert_eq!(marks, expected, "{}", case["name"]);
            let concepts: Vec<&str> = marks.iter().map(|mark| mark.concept()).collect();
            assert_eq!(serde_json::json!(concepts), case["expected"], "{}", case["name"]);
        }
        assert_eq!(ChatMark::Unencrypted.label(), "Not encrypted");
    }

    #[test]
    fn dot_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["dotCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let groups: Vec<ChatsListGroup> = serde_json::from_value(input["groups"].clone()).unwrap();
            let reads: Vec<SessionReadRow> = rows(&input["reads"]);
            let read_refs: Vec<&SessionReadRow> = reads.iter().collect();
            assert_eq!(Some(chats_unread(&groups, &read_refs)), case["expected"].as_bool(), "{}", case["name"]);
        }
    }

    #[test]
    fn the_transcript_window_reads_the_fixture() {
        let spec = &CHATS.transcript;
        assert_eq!((spec.window, spec.window_step), (100, 100));
        assert_eq!(spec.follow_slack, 32.);
        assert_eq!(CHATS.copy.load_earlier, "Load earlier");
        assert_eq!(CHATS.test_ids.jump_to_bottom, "jump-to-bottom");
    }

    #[test]
    fn follow_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["followCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let decision = transcript_follow(&FollowInput {
                distance: input["distance"].as_f64().unwrap() as f32,
                slack: input["slack"].as_f64().map(|slack| slack as f32),
                event: serde_json::from_value(input["event"].clone()).unwrap(),
                held: input["held"].as_bool().unwrap_or(false),
                unseen: input["unseen"].as_u64().unwrap_or(0) as u32,
                added: input["added"].as_u64().map(|added| added as u32),
            });
            let expected = &case["expected"];
            let want = FollowDecision {
                follow: expected["follow"].as_bool().unwrap(),
                jump: expected["jump"].as_bool().unwrap(),
                hint: expected["hint"].as_bool().unwrap(),
                unseen: expected["unseen"].as_u64().unwrap() as u32,
            };
            assert_eq!(decision, want, "{}", case["name"]);
        }
    }

    #[test]
    fn window_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["windowCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let index = |value: &Value| value.as_u64().unwrap() as usize;
            let waiting: Vec<usize> = case["waitingIndexes"].as_array().unwrap().iter().map(index).collect();
            let pinned = case["pinnedStart"].as_u64().map(|pinned| pinned as usize);
            let start = transcript_window_start(
                index(&case["rowCount"]),
                &waiting,
                pinned,
                index(&case["loadedSteps"]),
            );
            assert_eq!(start, index(&case["start"]), "{}", case["name"]);
        }
    }
    #[test]
    fn digest_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["digestCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let digest = ConversationDigest::decode(Some(&case["digest"]));
            assert_eq!(digest.is_none(), case["digest"].is_null(), "{name}");
            let got: Vec<Value> = digest_messages(case["sessionId"].as_str().unwrap(), digest.as_ref())
                .into_iter()
                .map(|m| {
                    serde_json::json!({
                        "id": m.id,
                        "sessionId": m.session_id,
                        "authorKind": m.author_kind,
                        "authorId": m.author_id,
                        "authorSessionId": m.author_session_id,
                        "body": m.body,
                        "card": m.card,
                        "answeredAt": m.answered_at,
                        "consumedAt": m.consumed_at,
                        "createdAt": m.created_at,
                    })
                })
                .collect();
            assert_eq!(Value::Array(got), case["messages"], "{name}");
        }
        // A cell that is not a digest object = no digest.
        assert!(ConversationDigest::decode(Some(&Value::Bool(true))).is_none());
    }

    /// S-3: `agentRowCases` (TS `agentChatRows`), whole rows.
    #[test]
    fn agent_row_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["agentRowCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let agents: Vec<AgentRow> = serde_json::from_value(input["agents"].clone()).unwrap();
            let sessions: Vec<SessionRow> = rows(&input["sessions"]);
            let session_refs: Vec<&SessionRow> = sessions.iter().collect();
            let all = messages(&input["messages"]);
            let refs: Vec<&MessageRow> = all.iter().collect();
            let reads: Vec<SessionReadRow> = rows(&input["reads"]);
            let read_refs: Vec<&SessionReadRow> = reads.iter().collect();
            let got = agent_chat_rows(AgentChatRowsInput {
                agents: &agents,
                sessions: &session_refs,
                messages: &refs,
                reads: &read_refs,
                me: input["me"].as_str(),
                members: None,
                view: match input["view"].as_str() {
                    Some("archived") => ChatListView::Archived,
                    _ => ChatListView::List,
                },
                now: input["now"].as_str().unwrap(),
                utc_offset_minutes: input["utcOffsetMinutes"].as_i64().unwrap() as i32,
            });
            assert_eq!(serde_json::to_value(&got).unwrap(), case["expected"], "{}", case["name"]);
        }
        assert_eq!(CHATS.copy.sections.agents, "Agents");
        assert_eq!(CHATS.shell.chat_lead, "action-chat");
    }

    /// #EXP-1733: `appRowCases` (TS `appChatRows`), whole rows.
    #[test]
    fn app_row_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["appRowCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            // A fixture app is keyed `appId`: the `apps` row's `id`.
            let apps: Vec<AppRow> = input["apps"]
                .as_array()
                .unwrap()
                .iter()
                .map(|app| {
                    let mut app = app.clone();
                    let id = app["appId"].clone();
                    app.as_object_mut().unwrap().insert("id".to_string(), id);
                    row(&app, "app")
                })
                .collect();
            let app_refs: Vec<&AppRow> = apps.iter().collect();
            let sessions: Vec<SessionRow> = rows(&input["sessions"]);
            let session_refs: Vec<&SessionRow> = sessions.iter().collect();
            let all = messages(&input["messages"]);
            let refs: Vec<&MessageRow> = all.iter().collect();
            let reads: Vec<SessionReadRow> = rows(&input["reads"]);
            let read_refs: Vec<&SessionReadRow> = reads.iter().collect();
            let got = app_chat_rows(AppChatRowsInput {
                apps: &app_refs,
                sessions: &session_refs,
                messages: &refs,
                reads: &read_refs,
                me: input["me"].as_str(),
                members: None,
                view: match input["view"].as_str() {
                    Some("archived") => ChatListView::Archived,
                    _ => ChatListView::List,
                },
                now: input["now"].as_str().unwrap(),
                utc_offset_minutes: input["utcOffsetMinutes"].as_i64().unwrap() as i32,
            });
            assert_eq!(serde_json::to_value(&got).unwrap(), case["expected"], "{}", case["name"]);
        }
        assert_eq!(CHATS.copy.sections.apps, "Apps");
        assert_eq!(CHATS.test_ids.app_row, "chat-app-row");
        assert_eq!(CHATS.test_ids.board_chip, "board-chip");
    }

    /// #EXP-1836: `boardMineCases`, ids in input order.
    #[test]
    fn board_mine_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["boardMineCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let issues = case["issues"].as_array().unwrap();
            let got: Vec<&str> = board_mine_issues(issues, case["boardId"].as_str().unwrap(), case["me"].as_str(), |issue| {
                (issue["boardId"].as_str().unwrap(), issue["assigneeId"].as_str())
            })
            .into_iter()
            .map(|issue| issue["id"].as_str().unwrap())
            .collect();
            let expected: Vec<&str> = case["expected"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect();
            assert_eq!(got, expected, "{}", case["name"]);
        }
    }

    /// #EXP-1837: `railAgentCases` (TS `railAgents`), the ids in order.
    #[test]
    fn rail_agent_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["railAgentCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let agents = case["input"]["agents"].as_array().unwrap().clone();
            let apps = case["input"]["apps"].as_array().unwrap();
            let got: Vec<&str> = rail_agents(
                &agents,
                |agent| agent["agentId"].as_str().unwrap(),
                |agent| agent["assistant"].as_bool().unwrap_or(false),
                apps.iter().map(|app| app["agentId"].as_str()),
            )
            .into_iter()
            .map(|agent| agent["agentId"].as_str().unwrap())
            .collect();
            let expected: Vec<&str> = case["expected"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect();
            assert_eq!(got, expected, "{}", case["name"]);
        }
    }

    /// #FEED-239: `sidebarAgentCases` (TS `sidebarAgents`), the ids in order.
    #[test]
    fn sidebar_agent_cases_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["sidebarAgentCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let agents = case["input"]["agents"].as_array().unwrap().clone();
            let apps = case["input"]["apps"].as_array().unwrap();
            let got: Vec<&str> = sidebar_agents(
                &agents,
                |agent| agent["agentId"].as_str().unwrap(),
                apps.iter().map(|app| app["agentId"].as_str()),
            )
            .into_iter()
            .map(|agent| agent["agentId"].as_str().unwrap())
            .collect();
            let expected: Vec<&str> =
                case["expected"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect();
            assert_eq!(got, expected, "{}", case["name"]);
        }
    }
}
