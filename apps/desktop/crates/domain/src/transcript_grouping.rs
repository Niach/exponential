//! #EXP-1736: ONE transcript ×4, every chat a group chat. Who sent each
//! row, which rows share an avatar, the gaps between them, and the device's
//! session-input lines (`Report from …` / `Message from …`) read back as
//! the session that sent them. Byte-locked by
//! `packages/domain-contract/fixtures/transcript-grouping.json` (its
//! `$comment` is the spec); mirrors TS `src/transcript-grouping.ts`, iOS
//! ExpCore `TranscriptGrouping.swift`, Android `domain/TranscriptGrouping.kt`.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

runtime_fixture! { const TRANSCRIPT_GROUPING_JSON = "transcript-grouping.json"; }

/// `layout.maxWidth`: the bubble's width cap as a fraction of the column.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptMaxWidth {
    pub phone: f32,
    /// Anyone but the viewer's bubble on a phone.
    pub phone_in: f32,
    /// #FEED-239: the viewer's own bubble, every width (the column left of
    /// the own avatar).
    pub own: f32,
    pub wide: f32,
}

/// The fixture's `layout` (px unless noted).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptLayout {
    /// THE Avatar's side beside a group.
    pub avatar: f32,
    /// The space between the avatar and the bubble column.
    pub avatar_gap: f32,
    /// The space above a row inside a group.
    pub gap_in_group: f32,
    /// The space above a row that starts a group (or a full row).
    pub gap_between: f32,
    pub max_width: TranscriptMaxWidth,
    /// The bubble's corner radius.
    pub radius: f32,
    /// The sender name's type size.
    pub name_size: f32,
}

/// The fixture's `copy`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptCopy {
    /// The name of a member whose row did not sync.
    pub former_member: String,
    /// The mark a cross-session sender's name ends with.
    pub link_chevron: String,
    /// #EXP-1772: the inline marker's label per system-input key.
    pub markers: std::collections::BTreeMap<String, String>,
    /// #EXP-1873: the quiet check-in line's label (one, `{count}` many).
    pub check_in: String,
    pub check_ins: String,
    /// #EXP-1873: between the label and the last firing's `HH:mm`.
    pub check_in_time_separator: String,
    /// #FEED-317: between a run's first and last tick's `HH:mm`.
    pub check_in_time_range: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Fixture {
    layout: TranscriptLayout,
    copy: TranscriptCopy,
    /// #EXP-1864: the Exponential tool rows that draw as THE inline marker.
    notices: std::collections::BTreeMap<String, String>,
    /// #EXP-1873: the chat-transcript specimen's check-ins.
    #[serde(rename = "checkInSpecimen")]
    check_in_specimen: Vec<CheckInSpecimenRow>,
    #[serde(rename = "checkInSpecimenAgent")]
    check_in_specimen_agent: CheckInSpecimenAgent,
    /// #FEED-256: the blank characters.
    blank: BlankSpec,
    /// #EXP-2741: a forwarded ask's leads and agent-only lines.
    ask: AskSpec,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AskLeads {
    private_plan: String,
    private_question: String,
    plan: String,
    question: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AskSpec {
    leads: AskLeads,
    agent_lines: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlankSpec {
    code_points: Vec<String>,
}

static BLANK_CODE_POINTS: LazyLock<std::collections::HashSet<char>> = LazyLock::new(|| {
    FIXTURE
        .blank
        .code_points
        .iter()
        .map(|hex| char::from_u32(u32::from_str_radix(hex, 16).expect("blank.codePoints are hex")).expect("a scalar"))
        .collect()
});

/// #FEED-256 / #FEED-254 BLANK TEXT ×5 (`isBlankText`, `blankCases`): every
/// character is one of `blank.codePoints` (the empty text too). Never
/// `str::trim`: it keeps U+200B and U+FEFF.
pub fn is_blank_text(text: &str) -> bool {
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if BLANK_CODE_POINTS.contains(&c) {
            at += c.len_utf8();
            continue;
        }
        // #FEED-255: an entity genUI's markdown decodes to an invisible character.
        let end = if c == '&' { blank_reference_end(text, at, |code| char::from_u32(code).is_some_and(|c| BLANK_CODE_POINTS.contains(&c))) } else { None };
        let Some(end) = end else { return false };
        at = end;
    }
    true
}

/// #FEED-255 (transcript-grouping.json `blank.$comment`): the byte index after
/// the character reference at `at` when it decodes to a code point `blank`
/// accepts (`&#8203;`, `&#x200B;`, `&nbsp;`, as genUI's markdown decodes), else None.
fn blank_reference_end(text: &str, at: usize, blank: impl Fn(u32) -> bool) -> Option<usize> {
    let rest = &text[at..];
    if rest.starts_with("&nbsp;") {
        return Some(at + 6);
    }
    let after = rest.strip_prefix("&#")?;
    let (hex, digits) = match after.strip_prefix('x').or_else(|| after.strip_prefix('X')) {
        Some(digits) => (true, digits),
        None => (false, after),
    };
    let count = digits.bytes().take_while(|b| if hex { b.is_ascii_hexdigit() } else { b.is_ascii_digit() }).count();
    if count < 1 || count > (if hex { 6 } else { 7 }) || digits.as_bytes().get(count) != Some(&b';') {
        return None;
    }
    let code = u32::from_str_radix(&digits[..count], if hex { 16 } else { 10 }).ok()?;
    (code > 0 && code <= 0x10FFFF && blank(code)).then(|| at + (rest.len() - digits.len()) + count + 1)
}

/// #EXP-1873: one row of `checkInSpecimen` (an agent chat's feed).
#[derive(Debug, Clone, Deserialize)]
pub struct CheckInSpecimenRow {
    pub kind: String,
    pub time: Option<String>,
    pub text: Option<String>,
}

/// #EXP-1873: the specimen ×4 draws these through [`feed_rows`].
pub fn check_in_specimen() -> &'static [CheckInSpecimenRow] {
    &FIXTURE.check_in_specimen
}

/// #EXP-1873 `checkInSpecimenAgent`: the agent whose real bubble (avatar,
/// name, tail) answers in the specimen.
#[derive(Debug, Clone, Deserialize)]
pub struct CheckInSpecimenAgent {
    pub name: String,
    pub icon: Option<String>,
    pub color: Option<String>,
}

pub fn check_in_specimen_agent() -> &'static CheckInSpecimenAgent {
    &FIXTURE.check_in_specimen_agent
}

static FIXTURE: LazyLock<Fixture> = LazyLock::new(|| {
    serde_json::from_str(TRANSCRIPT_GROUPING_JSON).expect("transcript-grouping.json parses")
});

/// `layout` of transcript-grouping.json.
pub fn layout() -> &'static TranscriptLayout {
    &FIXTURE.layout
}

/// `copy` of transcript-grouping.json.
pub fn copy() -> &'static TranscriptCopy {
    &FIXTURE.copy
}

/// #EXP-1864 NOTICES ×4 (`traceNotice`, `noticeCases`): the label an
/// Exponential tool row draws as THE inline marker (its own full-width line,
/// never a trace beside the avatar, never in a tool run), else None. The name
/// must END in the contract prefix + a `notices` row, whatever namespace
/// sits before it (`expToolDisplay`'s match).
pub fn trace_notice(tool_name: &str) -> Option<&'static str> {
    let name = tool_name.trim();
    FIXTURE.notices.iter().find_map(|(row, label)| {
        (name.len() > row.len()
            && name.ends_with(row.as_str())
            && name[..name.len() - row.len()].ends_with(crate::contract::EXP_TOOL_PREFIX))
        .then_some(label.as_str())
    })
}

/// What a transcript row is to the grouping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscriptItemKind {
    /// A card-less message row, a child's report, a pending input.
    Message,
    /// A tool, thought or subagent line of the agent's work.
    Trace,
    /// Every card (full width, never grouped).
    Full,
}

impl TranscriptItemKind {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "message" => Some(Self::Message),
            "trace" => Some(Self::Trace),
            "full" => Some(Self::Full),
            _ => None,
        }
    }
}

/// One row of the transcript, as the grouping reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptItem {
    pub id: String,
    pub kind: TranscriptItemKind,
    /// `message` only: `user` | `agent` | `system`.
    pub author_kind: Option<String>,
    pub author_id: Option<String>,
    pub author_session_id: Option<String>,
}

impl TranscriptItem {
    /// A `trace` row.
    pub fn trace(id: impl Into<String>) -> Self {
        Self { id: id.into(), kind: TranscriptItemKind::Trace, author_kind: None, author_id: None, author_session_id: None }
    }

    /// A `full` row.
    pub fn full(id: impl Into<String>) -> Self {
        Self { id: id.into(), kind: TranscriptItemKind::Full, author_kind: None, author_id: None, author_session_id: None }
    }

    /// A `message` row.
    pub fn message(
        id: impl Into<String>,
        author_kind: &str,
        author_id: Option<&str>,
        author_session_id: Option<&str>,
    ) -> Self {
        Self {
            id: id.into(),
            kind: TranscriptItemKind::Message,
            author_kind: Some(author_kind.to_string()),
            author_id: author_id.map(str::to_string),
            author_session_id: author_session_id.map(str::to_string),
        }
    }
}

/// The chat whose transcript this is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptChat {
    /// The session whose conversation this is.
    pub session_id: String,
    pub title: String,
    pub agent_id: Option<String>,
    /// The session that started it (session-chat.json `origin`, from the
    /// synced rows), else `None`.
    pub origin_session_id: Option<String>,
    /// The items begin at the conversation's first message (no earlier rows
    /// to load). The origin applies only then.
    pub from_start: bool,
}

impl Default for TranscriptChat {
    fn default() -> Self {
        Self { session_id: String::new(), title: String::new(), agent_id: None, origin_session_id: None, from_start: true }
    }
}

/// A member the transcript can name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptMember {
    pub id: String,
    pub name: String,
}

/// An agent the transcript can name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptAgent {
    pub id: String,
    pub name: String,
}

/// A session the transcript knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptSession {
    pub id: String,
    pub title: String,
    pub agent_id: Option<String>,
}

/// [`transcript_layout`]'s input.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TranscriptInput {
    pub viewer_id: Option<String>,
    pub chat: TranscriptChat,
    pub members: Vec<TranscriptMember>,
    pub agents: Vec<TranscriptAgent>,
    pub sessions: Vec<TranscriptSession>,
    pub items: Vec<TranscriptItem>,
}

/// Which avatar a sender wears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SenderKind {
    /// A person: the Avatar's initials in the member's hue.
    Member,
    /// An agent: its own avatar (`id` = the agent).
    Agent,
    /// A session: the muted session avatar with its glyph (`id` = the session).
    Session,
}

impl SenderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Member => "member",
            Self::Agent => "agent",
            Self::Session => "session",
        }
    }
}

/// Who sent a row.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TranscriptSender {
    pub kind: SenderKind,
    pub id: String,
    pub name: String,
    /// A cross-session sender: the session a press opens.
    pub link: Option<String>,
}

impl TranscriptSender {
    /// The name line as it reads: a cross-session sender's ends with ` ›`.
    pub fn display_name(&self) -> String {
        match self.link {
            Some(_) => format!("{} {}", self.name, copy().link_chevron),
            None => self.name.clone(),
        }
    }
}

/// Where a row sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TranscriptSide {
    /// The viewer's own: right, under the VIEWER's avatar (#FEED-239), no name.
    Own,
    /// Anyone else: left, under the sender's avatar.
    Other,
    /// A card: full width, never grouped.
    Full,
}

impl TranscriptSide {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::Other => "other",
            Self::Full => "full",
        }
    }
}

/// One row's place in the transcript.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptRowLayout {
    pub id: String,
    pub side: TranscriptSide,
    pub sender: Option<TranscriptSender>,
    /// The sender's avatar beside this row (a group's first row).
    pub avatar: bool,
    /// The sender's name above this row (a group's first message).
    pub name: bool,
    /// #EXP-1876: THE bubble tail on this row (a group's first message):
    /// genUI MessageBubble `tail` start for others, end for own.
    pub tail: bool,
    /// The space above the row, px.
    pub gap: f32,
}

/// THE grouping (the TS `transcriptLayout`).
pub fn transcript_layout(input: &TranscriptInput) -> Vec<TranscriptRowLayout> {
    let chat = &input.chat;
    let sessions: HashMap<&str, &TranscriptSession> =
        input.sessions.iter().map(|session| (session.id.as_str(), session)).collect();
    let members: HashMap<&str, &str> = input.members.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect();
    let agents: HashMap<&str, &str> = input.agents.iter().map(|a| (a.id.as_str(), a.name.as_str())).collect();
    let from_session = |id: Option<&str>| -> Option<TranscriptSender> {
        let id = id.filter(|id| !id.is_empty() && *id != chat.session_id)?;
        let session = sessions.get(id)?;
        Some(match session.agent_id.as_deref().filter(|agent| !agent.is_empty()) {
            Some(agent) => TranscriptSender {
                kind: SenderKind::Agent,
                id: agent.to_string(),
                name: session.title.clone(),
                link: Some(session.id.clone()),
            },
            None => TranscriptSender {
                kind: SenderKind::Session,
                id: session.id.clone(),
                name: session.title.clone(),
                link: Some(session.id.clone()),
            },
        })
    };
    let own_agent = match chat.agent_id.as_deref().filter(|agent| !agent.is_empty()) {
        Some(agent) => TranscriptSender {
            kind: SenderKind::Agent,
            id: agent.to_string(),
            name: agents.get(agent).map_or_else(|| chat.title.clone(), |name| name.to_string()),
            link: None,
        },
        None => TranscriptSender {
            kind: SenderKind::Session,
            id: chat.session_id.clone(),
            name: chat.title.clone(),
            link: None,
        },
    };
    let viewer = input.viewer_id.as_deref().filter(|viewer| !viewer.is_empty());
    let mut origin_pending = chat.from_start && chat.origin_session_id.as_deref().is_some_and(|id| !id.is_empty());
    let layout = layout();

    let mut out: Vec<TranscriptRowLayout> = Vec::with_capacity(input.items.len());
    // A group = the same sender (kind + id + link; `own` = one sender).
    let mut prev_key: Option<(TranscriptSide, Option<(SenderKind, String, Option<String>)>)> = None;
    let mut group_named = false;
    let mut group_tailed = false;
    for item in &input.items {
        let author_kind = item.author_kind.as_deref();
        let author_session = item.author_session_id.as_deref().filter(|id| !id.is_empty());
        let (side, sender) = if item.kind == TranscriptItemKind::Full
            || (item.kind == TranscriptItemKind::Message && author_kind == Some("system"))
        {
            (TranscriptSide::Full, None)
        } else if item.kind == TranscriptItemKind::Trace {
            (TranscriptSide::Other, Some(own_agent.clone()))
        } else {
            let own = author_kind == Some("user") && viewer.is_some() && item.author_id.as_deref() == viewer;
            let cross = from_session(author_session);
            // The origin: the conversation's first INPUT (a person's row or a
            // known session's), unless it names its own sender; the agent's
            // own output never takes it.
            let is_input = author_kind == Some("user") || cross.is_some();
            let origin = if origin_pending && is_input && cross.is_none() {
                from_session(chat.origin_session_id.as_deref())
            } else {
                None
            };
            if is_input {
                origin_pending = false;
            }
            if let Some(cross) = cross {
                (TranscriptSide::Other, Some(cross))
            } else if let Some(origin) = origin {
                (TranscriptSide::Other, Some(origin))
            } else if own {
                (TranscriptSide::Own, None)
            } else if author_kind == Some("user") {
                let id = item.author_id.clone().unwrap_or_default();
                let name =
                    members.get(id.as_str()).map_or_else(|| copy().former_member.clone(), |name| name.to_string());
                (TranscriptSide::Other, Some(TranscriptSender { kind: SenderKind::Member, id, name, link: None }))
            } else {
                (TranscriptSide::Other, Some(own_agent.clone()))
            }
        };
        let key = match side {
            TranscriptSide::Full => None,
            TranscriptSide::Own => Some((TranscriptSide::Own, None)),
            TranscriptSide::Other => Some((
                TranscriptSide::Other,
                sender.as_ref().map(|sender| (sender.kind, sender.id.clone(), sender.link.clone())),
            )),
        };
        let same_group = key.is_some() && key == prev_key;
        if !same_group {
            group_named = false;
            group_tailed = false;
        }
        let name = side == TranscriptSide::Other && item.kind == TranscriptItemKind::Message && !group_named;
        if name {
            group_named = true;
        }
        let tail = side != TranscriptSide::Full && item.kind == TranscriptItemKind::Message && !group_tailed;
        if tail {
            group_tailed = true;
        }
        let gap = if out.is_empty() {
            0.
        } else if same_group {
            layout.gap_in_group
        } else {
            layout.gap_between
        };
        out.push(TranscriptRowLayout {
            id: item.id.clone(),
            side,
            sender,
            // #FEED-239: the viewer's own group wears THEIR avatar on the right.
            avatar: side != TranscriptSide::Full && !same_group,
            name,
            tail,
            gap,
        });
        prev_key = key;
    }
    out
}

/// What a session input line says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossSessionKind {
    Report,
    Message,
}

impl CrossSessionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Report => "report",
            Self::Message => "message",
        }
    }
}

/// A session input as the device words it (`coding::pickup::input_text`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossSessionInput {
    pub kind: CrossSessionKind,
    pub name: String,
    pub session_id: String,
    pub body: String,
}

static INPUT_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(Report|Message) from (.+?) \(session ([^,)\s]+)(, ended)?\): ([\s\S]*)$")
        .expect("the session-input pattern compiles")
});

/// `Report from <name> (session <id>, ended): <summary>` /
/// `Message from <name> (session <id>): <body>` read back, else `None` (a
/// person's prompt).
pub fn cross_session_input(text: &str) -> Option<CrossSessionInput> {
    let captures = INPUT_PATTERN.captures(text)?;
    Some(CrossSessionInput {
        kind: if &captures[1] == "Report" { CrossSessionKind::Report } else { CrossSessionKind::Message },
        name: captures[2].to_string(),
        session_id: captures[3].to_string(),
        body: captures[5].to_string(),
    })
}

// #EXP-1772: only real messages are bubbles. A system input (a schedule or
// event firing, a PR or session status line) is THE inline marker, drawn
// only above the agent's reply to it.

/// A feed input read back (`feedInput`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedInput {
    /// A device-tagged (or the server's own untagged firing) system line:
    /// `key` of `copy.markers`, `label` its copy.
    Marker { key: String, label: String },
    /// Another session's message or a child's report.
    Relay { name: String, session_id: String, body: String, report: bool },
    /// #EXP-1990: a member's message in a team agent's group chat.
    Member { name: String, user_id: String, body: String },
}

static MEMBER_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^Message from (.+?) \(member ([^,)\s]+)\): ([\s\S]*)$").expect("the member-input pattern compiles")
});

/// #EXP-3020 fixture `spoken.lead`: where the ARC skill starts in the agent's
/// input ([`crate::arc_skill::with_arc_skill`]).
pub const SPOKEN_LEAD: &str = "\n\n[arc] The user spoke this on their ARC.";

/// #EXP-3020 (`spokenInputCases`): a message spoken on an ARC without the
/// skill the device adds for the agent; any other text as it is.
pub fn spoken_words(text: &str) -> &str {
    text.split_once(SPOKEN_LEAD).map_or(text, |(words, _)| words)
}

/// #EXP-1990 (`memberInputCases`): a person's message as the device words
/// it in a team agent's group chat (`coding::pickup::input_text`), so the
/// agent and the transcript know who wrote it.
pub fn member_input(name: &str, user_id: &str, body: &str) -> String {
    format!("Message from {name} (member {user_id}): {body}")
}

/// #FEED-312 (`memberCommandCases`): the body is one of the composer's builtin
/// commands (contract `steerCommands`), which the device acts on: it is never
/// worded as a member's line. A command without an argument is the word alone.
pub fn is_steer_command(body: &str) -> bool {
    use crate::contract::{STEER_COMMAND_ARG_HINTS, STEER_COMMAND_NAMES};
    let Some(line) = body.trim().strip_prefix('/') else { return false };
    let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    STEER_COMMAND_NAMES
        .iter()
        .position(|known| *known == name)
        .is_some_and(|at| rest.trim().is_empty() || !STEER_COMMAND_ARG_HINTS[at].is_empty())
}

static TAG_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[([a-z_]+)\] ").expect("the tag pattern compiles"));
static SCHEDULE_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Schedule `[^`\n]+`[^\n]* fired").expect("the schedule pattern compiles"));
static EVENT_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Event `[^`\n]+` \(from ").expect("the event pattern compiles"));

fn marker(key: &str) -> Option<FeedInput> {
    let label = copy().markers.get(key)?;
    Some(FeedInput::Marker { key: key.to_string(), label: label.clone() })
}

/// A feed input: the device's tagged system line = a marker, another
/// session's input = a relay, a member's line in a group chat = a member
/// (#EXP-1990), else `None` (a person's prompt).
pub fn feed_input(text: &str) -> Option<FeedInput> {
    if let Some(found) = TAG_PATTERN.captures(text).and_then(|tag| marker(&tag[1])) {
        return Some(found);
    }
    if SCHEDULE_PATTERN.is_match(text) {
        return marker("schedule");
    }
    if EVENT_PATTERN.is_match(text) {
        return marker("event");
    }
    if let Some(member) = MEMBER_PATTERN.captures(text) {
        return Some(FeedInput::Member {
            name: member[1].to_string(),
            user_id: member[2].to_string(),
            body: member[3].to_string(),
        });
    }
    let cross = cross_session_input(text)?;
    Some(FeedInput::Relay {
        name: cross.name,
        session_id: cross.session_id,
        body: cross.body,
        report: cross.kind == CrossSessionKind::Report,
    })
}

/// #EXP-2741: what a forwarded ask is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskInputKind {
    Plan,
    Question,
}

impl AskInputKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Question => "question",
        }
    }
}

/// #EXP-2741 (`askInputCases`): a relay body that is a child's forwarded ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskInput {
    pub kind: AskInputKind,
    pub private: bool,
    /// The body without the agent-only `Decide with …` / `Answer with …` /
    /// `Read it with …` lines, end-trimmed.
    pub text: String,
}

/// #EXP-2741 (`askInputCases`): the relay body's ask lead (the private ones
/// first) gives its kind; `text` drops every agent-only line. Else `None`.
pub fn ask_input(body: &str) -> Option<AskInput> {
    let leads = &FIXTURE.ask.leads;
    let (kind, private) = [
        (&leads.private_plan, AskInputKind::Plan, true),
        (&leads.private_question, AskInputKind::Question, true),
        (&leads.plan, AskInputKind::Plan, false),
        (&leads.question, AskInputKind::Question, false),
    ]
    .into_iter()
    .find(|(lead, _, _)| body.starts_with(lead.as_str()))
    .map(|(_, kind, private)| (kind, private))?;
    let agent_lines = &FIXTURE.ask.agent_lines;
    let text = body
        .split('\n')
        .filter(|line| !agent_lines.iter().any(|start| line.starts_with(start.as_str())))
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_string();
    Some(AskInput { kind, private, text })
}

/// A synced message as [`ask_origin`] reads it: its `card` as the synced
/// JSON (`None` = no card).
#[derive(Debug, Clone, Copy)]
pub struct AskMirror<'a> {
    pub id: &'a str,
    pub body: &'a str,
    pub card: Option<&'a serde_json::Value>,
    pub created_at: &'a str,
}

/// #EXP-2741 (`askOriginCases`): the origin message id of the relay's `ask`
/// mirror among the viewed session's synced messages (card.kind `ask`,
/// card.sessionId = the relay's, a string messageId, the same body trimmed;
/// the newest by createdAt, then id), else `None`.
pub fn ask_origin<'a>(session_id: &str, body: &str, messages: impl IntoIterator<Item = AskMirror<'a>>) -> Option<String> {
    let body = body.trim();
    let mut best: Option<(AskMirror<'a>, &'a str)> = None;
    for message in messages {
        let Some(card) = message.card else { continue };
        if card.get("kind").and_then(|v| v.as_str()) != Some("ask")
            || card.get("sessionId").and_then(|v| v.as_str()) != Some(session_id)
        {
            continue;
        }
        let Some(origin) = card.get("messageId").and_then(|v| v.as_str()) else { continue };
        if message.body.trim() != body {
            continue;
        }
        let newer = best.as_ref().is_none_or(|(held, _)| {
            message.created_at > held.created_at || (message.created_at == held.created_at && message.id > held.id)
        });
        if newer {
            best = Some((message, origin));
        }
    }
    best.map(|(_, origin)| origin.to_string())
}

/// What a feed row is to `markers_shown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedRowKind {
    /// A system input (`feed_input` = a marker).
    Marker,
    /// Any other input (a person's prompt, a relay).
    Input,
    /// Agent prose with text.
    Reply,
    /// Work, cards, everything else.
    Other,
}

impl FeedRowKind {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "marker" => Some(Self::Marker),
            "input" => Some(Self::Input),
            "reply" => Some(Self::Reply),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// Per row: is it drawn? A marker only when a reply follows it before the
/// next input or marker; every other row always.
pub fn markers_shown(kinds: &[FeedRowKind]) -> Vec<bool> {
    let mut shown = vec![true; kinds.len()];
    let mut pending: Option<usize> = None;
    for (index, kind) in kinds.iter().enumerate() {
        match kind {
            FeedRowKind::Marker | FeedRowKind::Input => {
                if let Some(at) = pending {
                    shown[at] = false;
                }
                pending = (*kind == FeedRowKind::Marker).then_some(index);
            }
            FeedRowKind::Reply => pending = None,
            FeedRowKind::Other => {}
        }
    }
    if let Some(at) = pending {
        shown[at] = false;
    }
    shown
}

/// #EXP-1873: a feed row as [`feed_rows`] reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedRowRole {
    /// A schedule firing (a check-in).
    Schedule,
    /// Every other marker (an event, a PR or session line).
    Marker,
    Input,
    Reply,
    /// The quiet notice row (`session_self_quiet`).
    Quiet,
    /// An agent turn with blank text: never drawn.
    Blank,
    /// #FEED-317: the agent's work (a tool line or run, an Exponential tool
    /// run, a thought, a subagent line; never a notice or a `show` call).
    Work,
    /// Everything else drawn (cards, a `show` call).
    Other,
}

impl FeedRowRole {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "schedule" => Some(Self::Schedule),
            "marker" => Some(Self::Marker),
            "input" => Some(Self::Input),
            "reply" => Some(Self::Reply),
            "quiet" => Some(Self::Quiet),
            "blank" => Some(Self::Blank),
            "work" => Some(Self::Work),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// #EXP-1873: per row, hidden, drawn as itself, or THE check-in line
/// covering n quiet check-ins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedRowShown {
    Hidden,
    Row,
    CheckIn(u32),
}

/// #EXP-1873 + #FEED-317 (`checkInCases`): a quiet tick (a schedule firing
/// whose turn called quiet and said nothing visible: work folds in) is one
/// line; consecutive ones collapse onto the last.
pub fn feed_rows(kinds: &[FeedRowRole]) -> Vec<FeedRowShown> {
    let marker_kinds: Vec<FeedRowKind> = kinds
        .iter()
        .map(|kind| match kind {
            FeedRowRole::Schedule | FeedRowRole::Marker => FeedRowKind::Marker,
            FeedRowRole::Input => FeedRowKind::Input,
            FeedRowRole::Reply => FeedRowKind::Reply,
            FeedRowRole::Quiet | FeedRowRole::Blank | FeedRowRole::Work | FeedRowRole::Other => FeedRowKind::Other,
        })
        .collect();
    let mut shown: Vec<FeedRowShown> = markers_shown(&marker_kinds)
        .into_iter()
        .zip(kinds)
        .map(|(drawn, kind)| if drawn && *kind != FeedRowRole::Blank { FeedRowShown::Row } else { FeedRowShown::Hidden })
        .collect();
    for (start, kind) in kinds.iter().enumerate() {
        if *kind != FeedRowRole::Schedule {
            continue;
        }
        let end = (start + 1..kinds.len())
            .find(|&index| matches!(kinds[index], FeedRowRole::Schedule | FeedRowRole::Marker | FeedRowRole::Input))
            .unwrap_or(kinds.len());
        let mut quiet = false;
        let mut answered = false;
        for row in &kinds[start + 1..end] {
            match row {
                FeedRowRole::Other | FeedRowRole::Reply => answered = true,
                FeedRowRole::Quiet => quiet = true,
                _ => {}
            }
            if answered {
                break;
            }
        }
        if answered || !quiet {
            continue;
        }
        shown[start] = FeedRowShown::CheckIn(1);
        for row in &mut shown[start + 1..end] {
            *row = FeedRowShown::Hidden;
        }
    }
    let mut line: Option<usize> = None;
    for index in 0..shown.len() {
        match shown[index] {
            FeedRowShown::CheckIn(count) => {
                if let Some(at) = line {
                    if let FeedRowShown::CheckIn(before) = shown[at] {
                        shown[index] = FeedRowShown::CheckIn(before + count);
                    }
                    shown[at] = FeedRowShown::Hidden;
                }
                line = Some(index);
            }
            FeedRowShown::Row => line = None,
            FeedRowShown::Hidden => {}
        }
    }
    shown
}

/// #FEED-317: the rows a schedule line at `index` covers ([`feed_rows`]
/// gave it `count`): the last `count` schedule rows up to and including it,
/// oldest first.
pub fn check_in_ticks(kinds: &[FeedRowRole], index: usize, count: u32) -> Vec<usize> {
    let mut ticks: Vec<usize> = (0..=index.min(kinds.len().saturating_sub(1)))
        .rev()
        .filter(|&at| kinds.get(at) == Some(&FeedRowRole::Schedule))
        .take(count as usize)
        .collect();
    ticks.reverse();
    ticks
}

/// #EXP-1873 + #FEED-317 (`checkInLabelCases`): the schedule line's text,
/// `Schedule ×5 · 11:15–12:15`.
pub fn check_in_label(count: u32, first: Option<&str>, last: Option<&str>) -> String {
    let copy = copy();
    let label = match count {
        1 => copy.check_in.clone(),
        _ => copy.check_ins.replace("{count}", &count.to_string()),
    };
    let first = first.filter(|t| !t.is_empty());
    let last = last.filter(|t| !t.is_empty());
    let time = match (first, last) {
        (Some(first), Some(last)) if first != last => Some(format!("{first}{}{last}", copy.check_in_time_range)),
        _ => last.or(first).map(str::to_owned),
    };
    match time {
        Some(time) => format!("{label}{}{time}", copy.check_in_time_separator),
        None => label,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn fixture() -> Value {
        serde_json::from_str(&crate::whole_fixture("transcript-grouping.json")).unwrap()
    }

    fn opt(value: &Value) -> Option<String> {
        value.as_str().map(str::to_string)
    }

    fn input_of(value: &Value) -> TranscriptInput {
        let chat = &value["chat"];
        TranscriptInput {
            viewer_id: opt(&value["viewerId"]),
            chat: TranscriptChat {
                session_id: chat["sessionId"].as_str().unwrap().to_string(),
                title: chat["title"].as_str().unwrap().to_string(),
                agent_id: opt(&chat["agentId"]),
                origin_session_id: opt(&chat["originSessionId"]),
                from_start: chat["fromStart"].as_bool().unwrap_or(true),
            },
            members: value["members"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| TranscriptMember { id: opt(&m["id"]).unwrap(), name: opt(&m["name"]).unwrap() })
                .collect(),
            agents: value["agents"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| TranscriptAgent { id: opt(&a["id"]).unwrap(), name: opt(&a["name"]).unwrap() })
                .collect(),
            sessions: value["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| TranscriptSession {
                    id: opt(&s["id"]).unwrap(),
                    title: opt(&s["title"]).unwrap(),
                    agent_id: opt(&s["agentId"]),
                })
                .collect(),
            items: value["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| TranscriptItem {
                    id: opt(&item["id"]).unwrap(),
                    kind: TranscriptItemKind::parse(item["kind"].as_str().unwrap()).unwrap(),
                    author_kind: opt(&item["authorKind"]),
                    author_id: opt(&item["authorId"]),
                    author_session_id: opt(&item["authorSessionId"]),
                })
                .collect(),
        }
    }

    fn row_json(row: &TranscriptRowLayout) -> Value {
        json!({
            "id": row.id,
            "side": row.side.as_str(),
            "sender": row.sender.as_ref().map(|sender| json!({
                "kind": sender.kind.as_str(),
                "id": sender.id,
                "name": sender.name,
                "link": sender.link,
            })),
            "avatar": row.avatar,
            "name": row.name,
            "tail": row.tail,
            "gap": row.gap,
        })
    }

    fn same_number(a: &Value, b: &Value) -> bool {
        match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() < 1e-9,
            _ => a == b,
        }
    }

    #[test]
    fn every_case_matches_the_whole_expected_array() {
        let fixture = fixture();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let got: Vec<Value> = transcript_layout(&input_of(&case["input"])).iter().map(row_json).collect();
            let expected = case["expected"].as_array().unwrap();
            assert_eq!(got.len(), expected.len(), "{name}: row count");
            for (got, expected) in got.iter().zip(expected) {
                for key in ["id", "side", "sender", "avatar", "name"] {
                    assert_eq!(got[key], expected[key], "{name}: {key} of {}", expected["id"]);
                }
                assert!(same_number(&got["gap"], &expected["gap"]), "{name}: gap of {}", expected["id"]);
            }
        }
    }

    #[test]
    fn every_input_case_parses() {
        let fixture = fixture();
        let cases = fixture["inputCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let got = cross_session_input(case["text"].as_str().unwrap()).map(|input| {
                json!({
                    "kind": input.kind.as_str(),
                    "name": input.name,
                    "sessionId": input.session_id,
                    "body": input.body,
                })
            });
            assert_eq!(got.unwrap_or(Value::Null), case["expected"], "{name}");
        }
    }

    /// #EXP-3020: `spokenInputCases`, and what the device really hands the
    /// agent reads as the words.
    #[test]
    fn every_spoken_input_case_reads() {
        let fixture = fixture();
        assert_eq!(fixture["spoken"]["lead"], SPOKEN_LEAD);
        for case in fixture["spokenInputCases"].as_array().unwrap() {
            assert_eq!(spoken_words(case["text"].as_str().unwrap()), case["expected"], "{}", case["name"]);
        }
        assert_eq!(spoken_words(&crate::arc_skill::with_arc_skill("What's next?", Some("arc"))), "What's next?");
    }

    #[test]
    fn every_feed_input_case_reads() {
        let fixture = fixture();
        let cases = fixture["feedInputCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let got = feed_input(case["text"].as_str().unwrap()).map(|input| match input {
                FeedInput::Marker { key, label } => json!({"kind": "marker", "key": key, "label": label}),
                FeedInput::Relay { name, session_id, body, report } => json!({
                    "kind": "relay",
                    "name": name,
                    "sessionId": session_id,
                    "body": body,
                    "report": report,
                }),
                FeedInput::Member { name, user_id, body } => {
                    json!({"kind": "member", "name": name, "userId": user_id, "body": body})
                }
            });
            assert_eq!(got.unwrap_or(Value::Null), case["expected"], "{name}");
        }
    }

    /// #EXP-2741: `askInputCases`.
    #[test]
    fn every_ask_input_case_reads() {
        let fixture = fixture();
        let cases = fixture["askInputCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let got = ask_input(case["body"].as_str().unwrap()).map(|ask| {
                json!({"kind": ask.kind.as_str(), "private": ask.private, "text": ask.text})
            });
            assert_eq!(got.unwrap_or(Value::Null), case["expected"], "{name}");
        }
    }

    /// #EXP-2741: `askOriginCases`.
    #[test]
    fn every_ask_origin_case_matches() {
        let fixture = fixture();
        let cases = fixture["askOriginCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let messages = case["messages"].as_array().unwrap();
            let got = ask_origin(
                case["relay"]["sessionId"].as_str().unwrap(),
                case["relay"]["body"].as_str().unwrap(),
                messages.iter().map(|m| AskMirror {
                    id: m["id"].as_str().unwrap(),
                    body: m["body"].as_str().unwrap(),
                    card: Some(&m["card"]).filter(|card| !card.is_null()),
                    created_at: m["createdAt"].as_str().unwrap(),
                }),
            );
            assert_eq!(got.map(Value::from).unwrap_or(Value::Null), case["expected"], "{name}");
        }
    }

    /// #FEED-312: `memberCommandCases`.
    #[test]
    fn member_command_cases_match_the_fixture() {
        for case in fixture()["memberCommandCases"].as_array().unwrap() {
            assert_eq!(is_steer_command(case["input"].as_str().unwrap()), case["expected"].as_bool().unwrap(), "{case}");
        }
    }

    /// #EXP-1990: `memberInputCases`, and each line reads back whole.
    #[test]
    fn every_member_input_case_words() {
        let fixture = fixture();
        let cases = fixture["memberInputCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let input = &case["input"];
            let (member, user_id, body) =
                (input["name"].as_str().unwrap(), input["userId"].as_str().unwrap(), input["body"].as_str().unwrap());
            let got = member_input(member, user_id, body);
            assert_eq!(got, case["expected"].as_str().unwrap(), "{name}");
            assert_eq!(
                feed_input(&got),
                Some(FeedInput::Member { name: member.into(), user_id: user_id.into(), body: body.into() }),
                "{name}"
            );
        }
    }

    #[test]
    fn every_marker_case_matches() {
        let fixture = fixture();
        let cases = fixture["markerCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let kinds: Vec<FeedRowKind> = case["kinds"]
                .as_array()
                .unwrap()
                .iter()
                .map(|kind| FeedRowKind::parse(kind.as_str().unwrap()).unwrap())
                .collect();
            let expected: Vec<bool> =
                case["expected"].as_array().unwrap().iter().map(|v| v.as_bool().unwrap()).collect();
            assert_eq!(markers_shown(&kinds), expected, "{name}");
        }
    }

    #[test]
    fn every_blank_case_matches() {
        let fixture = fixture();
        let cases = fixture["blankCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            assert_eq!(is_blank_text(case["text"].as_str().unwrap()), case["expected"].as_bool().unwrap(), "{name}");
        }
    }

    #[test]
    fn every_check_in_case_matches() {
        let fixture = fixture();
        let cases = fixture["checkInCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let kinds: Vec<FeedRowRole> = case["kinds"]
                .as_array()
                .unwrap()
                .iter()
                .map(|kind| FeedRowRole::parse(kind.as_str().unwrap()).unwrap())
                .collect();
            let got: Vec<Value> = feed_rows(&kinds)
                .into_iter()
                .map(|shown| match shown {
                    FeedRowShown::Hidden => json!(false),
                    FeedRowShown::Row => json!(true),
                    FeedRowShown::CheckIn(count) => json!(count),
                })
                .collect();
            assert_eq!(Value::Array(got), case["expected"], "{name}");
        }
    }

    #[test]
    fn every_check_in_label_case_matches() {
        let fixture = fixture();
        let cases = fixture["checkInLabelCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let count = case["count"].as_u64().unwrap() as u32;
            assert_eq!(
                check_in_label(count, case["first"].as_str(), case["last"].as_str()),
                case["expected"].as_str().unwrap(),
                "{name}"
            );
        }
    }

    #[test]
    fn the_layout_reads_the_fixture() {
        let layout = layout();
        assert_eq!(layout.avatar, 32.);
        assert_eq!(layout.avatar_gap, 8.);
        assert_eq!(layout.gap_in_group, 3.);
        assert_eq!(layout.gap_between, 12.);
        assert_eq!(layout.max_width.wide, 0.62);
        assert_eq!(layout.max_width.phone, 0.78);
        assert_eq!(layout.max_width.phone_in, 1.0);
        assert_eq!(layout.max_width.own, 1.0);
        assert_eq!(copy().link_chevron, "›");
    }

    #[test]
    fn every_notice_case_matches() {
        let fixture = fixture();
        let cases = fixture["noticeCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let got = trace_notice(case["toolName"].as_str().unwrap());
            assert_eq!(got.map(str::to_string), opt(&case["expected"]), "{name}");
        }
    }

    /// A notice's label is the contract row's `done` caption.
    #[test]
    fn every_notice_is_its_rows_done_caption() {
        let notices = fixture()["notices"].as_object().unwrap().clone();
        assert!(!notices.is_empty());
        for (row, label) in notices {
            let index = crate::contract::EXP_TOOL_NAMES
                .iter()
                .position(|name| *name == row)
                .unwrap_or_else(|| panic!("{row} has no expToolDisplay row"));
            assert_eq!(label.as_str().unwrap(), crate::contract::EXP_TOOL_DONE[index], "{row}");
        }
    }

    #[test]
    fn a_cross_session_name_ends_with_the_chevron() {
        let sender = TranscriptSender {
            kind: SenderKind::Session,
            id: "c1".into(),
            name: "Fix it".into(),
            link: Some("c1".into()),
        };
        assert_eq!(sender.display_name(), "Fix it ›");
    }
}
