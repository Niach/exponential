//! THE ask cards ×4 (`packages/domain-contract/src/ask-dock.ts`'s twin, iOS
//! ExpCore `AskDock.swift`, Android `domain/AskDock.kt`): a question or plan
//! card waiting on the viewer is a DockCard of THE Dock ([`crate::dock`]);
//! the composer never leaves. This file keeps the cards' own words: the
//! row's label and title, the plan options ONE list ×4 ([`plan_options`]), a
//! chat's waiting cards. Byte-locked by `fixtures/ask-dock.json`; pure.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use std::collections::HashMap;

use crate::rows::MessageRow;
use crate::session_tree::{SessionChatRow, ChatTab};

runtime_fixture! { const ASK_DOCK_JSON = "ask-dock.json"; }

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskDockCopy {
    pub plan_ready: String,
    pub question: String,
    pub back: String,
    pub feedback_placeholder: String,
    pub cancel: String,
    /// FEED-140: a plan the agent replaced with a newer one.
    pub superseded: String,
    /// #EXP-1561: a person dismissed it (waiting-cards.json).
    pub dismissed: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AskDockIcons {
    pub plan: String,
    pub question: String,
}

/// One of THE plan card's options (`planOptions`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PlanOption {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    /// `approved` | `rejected`.
    pub decision: String,
    pub fresh: bool,
}

/// `fixtures/ask-dock.json` minus its cases.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskDockSpec {
    pub copy: AskDockCopy,
    pub icons: AskDockIcons,
    pub plan_options: Vec<PlanOption>,
}

/// The cards' copy, icons and plan options.
pub static ASK_DOCK: LazyLock<AskDockSpec> =
    LazyLock::new(|| serde_json::from_str(ASK_DOCK_JSON).expect("ask-dock.json parses"));

/// THE plan card's options ×4: Yes · Yes, and start with a fresh context ·
/// No, keep planning (the last opens the feedback field).
pub fn plan_options() -> &'static [PlanOption] {
    &ASK_DOCK.plan_options
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskDockKind {
    Plan,
    Question,
}

/// A card waiting on the viewer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskDockPending {
    /// The card's id (a `messages.id`, or the session view's ask id).
    pub id: String,
    pub kind: AskDockKind,
    /// The plan, or the question's text (markdown).
    pub text: String,
    /// The asking session's name in a chat; `None` in the session view.
    pub session_name: Option<String>,
    /// Dock order, oldest first.
    pub created_at: i64,
    /// A plan's question count (a question: absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub questions: Option<usize>,
}

/// The option a decided plan card names as its answer.
pub fn plan_decision_label(decision: &str, fresh: bool) -> String {
    // FEED-140: a plan the agent replaced with a newer one.
    if decision == "superseded" {
        return ASK_DOCK.copy.superseded.clone();
    }
    // #EXP-1561: a person dismissed it (waiting-cards.json).
    if decision == "dismissed" {
        return ASK_DOCK.copy.dismissed.clone();
    }
    let wants_fresh = decision == "approved" && fresh;
    plan_options()
        .iter()
        .find(|option| option.decision == decision && option.fresh == wants_fresh)
        .map(|option| option.label.clone())
        .unwrap_or_default()
}

/// The header label of a card of `kind`.
pub fn ask_dock_label(kind: AskDockKind) -> &'static str {
    match kind {
        AskDockKind::Plan => &ASK_DOCK.copy.plan_ready,
        AskDockKind::Question => &ASK_DOCK.copy.question,
    }
}

/// The length of the block marker `line` starts with (a heading `#`–`######`,
/// a quote `>`, a list bullet `-`/`*`/`+`, an ordered `1.`/`1)`, a task box
/// `[ ]`/`[x]`, each with its trailing spaces), 0 = none. #EXP-2493: plain
/// scanning, so the phones' build carries no regex engine.
fn block_marker(line: &str) -> usize {
    let spaces = |rest: &str| rest.len() - rest.trim_start().len();
    let bytes = line.as_bytes();
    let hashes = bytes.iter().take_while(|b| **b == b'#').count();
    if (1..=6).contains(&hashes) {
        let gap = spaces(&line[hashes..]);
        return if gap > 0 { hashes + gap } else { 0 };
    }
    match bytes.first() {
        Some(b'>') => {
            let rest = &line[1..];
            1 + rest.chars().next().filter(|c| c.is_whitespace()).map_or(0, char::len_utf8)
        }
        Some(b'-' | b'*' | b'+') => {
            let gap = spaces(&line[1..]);
            if gap > 0 { 1 + gap } else { 0 }
        }
        Some(b'[') if bytes.len() >= 3 && matches!(bytes[1], b' ' | b'x' | b'X') && bytes[2] == b']' => {
            let gap = spaces(&line[3..]);
            if gap > 0 { 3 + gap } else { 0 }
        }
        Some(b) if b.is_ascii_digit() => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            if !matches!(bytes.get(digits), Some(b'.' | b')')) {
                return 0;
            }
            let gap = spaces(&line[digits + 1..]);
            if gap > 0 { digits + 1 + gap } else { 0 }
        }
        _ => 0,
    }
}

/// `[text](url)` reduced to `text` (the text runs to the first `]`, the url
/// to the first `)`), as the regex `\[([^\]]*)\]\([^)]*\)` did.
fn strip_links(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let link = after.find(']').and_then(|close| {
            let tail = &after[close + 1..];
            if !tail.starts_with('(') {
                return None;
            }
            tail[1..].find(')').map(|end| (close, close + 1 + 1 + end + 1))
        });
        out.push_str(&rest[..open]);
        match link {
            Some((close, consumed)) => {
                out.push_str(&after[..close]);
                rest = &after[consumed..];
            }
            None => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The first plain line of a markdown body: fenced code blocks skipped whole,
/// block markers (heading, quote, list, task box) stripped, links reduced to
/// their text, `**` / `__` / backticks dropped.
pub fn ask_dock_title(text: &str) -> String {
    let mut fenced = false;
    for raw in text.split('\n') {
        let mut line = raw.trim().to_string();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        loop {
            let marker = block_marker(&line);
            if marker == 0 {
                break;
            }
            line = line[marker..].to_string();
        }
        let line = strip_links(&line)
            .replace("**", "")
            .replace("__", "")
            .replace('`', "");
        let line = line.trim();
        if !line.is_empty() {
            return line.to_string();
        }
    }
    String::new()
}

/// A chat's waiting cards, in Conversation order: every plan row with no
/// decision and every unanswered question row, of ANY session in the tree.
/// `session_name` names the asking session (`None` = unnamed).
pub fn chat_pending_asks(
    rows: &[SessionChatRow],
    session_name: impl Fn(&str) -> Option<String>,
) -> Vec<AskDockPending> {
    rows.iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let (kind, text, session_id, questions) = match row {
                SessionChatRow::Plan { decision: None, plan, session_id, questions, .. } => {
                    (AskDockKind::Plan, plan, session_id, Some(questions.len()))
                }
                SessionChatRow::Question { answered: false, question, session_id, .. } => {
                    (AskDockKind::Question, question, session_id, None)
                }
                _ => return None,
            };
            Some(AskDockPending {
                id: row.id().to_string(),
                kind,
                text: text.clone(),
                session_name: session_name(session_id),
                created_at: index as i64,
                questions,
            })
        })
        .collect()
}

/// A chat's card captions: each session TAB's name (nested ones
/// included); the root (no tab) = `None`.
pub fn chat_session_names(tabs: &[ChatTab]) -> impl Fn(&str) -> Option<String> {
    let mut names: HashMap<String, String> = HashMap::new();
    for tab in tabs {
        if let ChatTab::Session { session_id, name, nested, .. } = tab {
            names.insert(session_id.clone(), name.clone());
            for item in nested {
                names.insert(item.session_id.clone(), item.name.clone());
            }
        }
    }
    move |session_id: &str| names.get(session_id).cloned()
}

// ── EXP-1398: THE session view's cards (`sessionCardsCases`, `anchorCases`) ──

/// A session view card's kind: what it draws as and which call posts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionCardKind {
    Plan,
    Question,
    Surface,
}

impl SessionCardKind {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Question => "question",
            Self::Surface => "surface",
        }
    }

    /// The LEGACY `session_self_*` display row of the call that posted this
    /// kind (old transcripts; S-3 retired the three ops for `show`).
    pub fn posting_call(self) -> &'static str {
        match self {
            Self::Plan => "session_self_plan",
            Self::Question => "session_self_ask",
            Self::Surface => "session_self_show",
        }
    }
}

/// One card of a session's own conversation; `waiting` = a plan with no
/// decision / an unanswered question (it also docks).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionCard {
    pub id: String,
    pub kind: SessionCardKind,
    pub waiting: bool,
}

/// The session view's cards, oldest first (createdAt, then id): every
/// `plan` / `question` card a TOOL posted (no `questionId`) and every
/// `surface` card. Each draws inline; a waiting one also docks.
pub fn session_cards(messages: &[MessageRow]) -> Vec<SessionCard> {
    let mut cards: Vec<(i64, &str, SessionCard)> = messages
        .iter()
        .filter_map(|message| {
            // EXP-1459: a locked ask cannot be answered here: it stays out.
            if message.locked().is_some() {
                return None;
            }
            let card = message.card.as_ref()?;
            let engine = card.get("questionId").is_some_and(|id| !id.is_null());
            let (kind, waiting) = match card.get("kind").and_then(serde_json::Value::as_str)? {
                "plan" if !engine => (SessionCardKind::Plan, card.get("decision").is_none_or(serde_json::Value::is_null)),
                "question" if !engine => (SessionCardKind::Question, message.answered_at.is_none()),
                "surface" => (SessionCardKind::Surface, false),
                _ => return None,
            };
            let at = message.created_at.as_deref().and_then(crate::instant::parse_instant).unwrap_or(0);
            Some((at, message.id.as_str(), SessionCard { id: message.id.clone(), kind, waiting }))
        })
        .collect();
    cards.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    cards.into_iter().map(|(_, _, card)| card).collect()
}

/// S-3: THE call that posts every kind now (`exponential_show`).
pub const SHOW_CARD_CALL: &str = "show";

/// The row a card-posting call NAME resolves to: a contract row (`show`,
/// any other Exponential tool), else a retired legacy row by the same prefix
/// rule, else None (another server's tool).
pub fn card_call_row(name: &str) -> Option<&'static str> {
    let name = name.trim();
    let legacy = [SessionCardKind::Plan, SessionCardKind::Question, SessionCardKind::Surface].map(SessionCardKind::posting_call);
    crate::contract::EXP_TOOL_NAMES.iter().copied().chain(legacy).find(|row| {
        name.len() > row.len()
            && name.ends_with(row)
            && name[..name.len() - row.len()].ends_with(crate::contract::EXP_TOOL_PREFIX)
    })
}

/// Where each session card draws: right after the SETTLED, unfailed call
/// that posted it. #FEED-231: a call naming its card (`cardId`, the
/// device's `preview.id`) anchors exactly that card, the NEWEST such call
/// winning, and never joins the count pool. The rest pair newest back PER
/// KIND over the legacy calls, then over the shared `show` calls (S-3),
/// counting only calls with no card id (an older device); a card with no
/// call left is unanchored (card order, the transcript's head), a WAITING
/// one the tail (#EXP-2087: after the transcript's last row). `calls` =
/// the feed's settled, unfailed Exponential calls in feed order: (feed item
/// id, display row, card id). Returns card INDICES into `cards` (id, kind,
/// waiting): (anchors, unanchored, tail, held).
///
/// #FEED-327 HELD CARDS: `older` = older transcript can still load above the
/// feed. While it holds, a card that no longer waits and has no call left is
/// `held` (card order), NOT drawn: the page bringing its call draws it right
/// after that call, never in a pile above the transcript.
pub fn anchor_session_cards(
    calls: &[(u64, &str, Option<&str>)],
    cards: &[(&str, SessionCardKind, bool)],
    older: bool,
) -> (HashMap<u64, Vec<usize>>, Vec<usize>, Vec<usize>, Vec<usize>) {
    let mut anchors: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut unanchored = Vec::new();
    let mut tail = Vec::new();
    let mut held = Vec::new();
    let mut named: HashMap<&str, u64> = HashMap::new();
    let mut pool: Vec<(u64, &str)> = Vec::new();
    for &(id, row, card) in calls {
        match card.filter(|card| !card.is_empty()) {
            Some(card) => {
                named.insert(card, id);
            }
            None => pool.push((id, row)),
        }
    }
    let mut used: HashMap<&str, usize> = HashMap::new();
    let mut take = |row: &'static str| {
        let skip = used.entry(row).or_default();
        let call = pool.iter().rev().filter(|(_, name)| *name == row).nth(*skip);
        if call.is_some() {
            *skip += 1;
        }
        call.map(|(id, _)| *id)
    };
    for (index, (card, kind, waiting)) in cards.iter().enumerate().rev() {
        let call = named.get(card).copied().or_else(|| take(kind.posting_call())).or_else(|| take(SHOW_CARD_CALL));
        match call {
            Some(id) => anchors.entry(id).or_default().insert(0, index),
            None if *waiting => tail.insert(0, index),
            None if older => held.insert(0, index),
            None => unanchored.insert(0, index),
        }
    }
    (anchors, unanchored, tail, held)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_tree::{SessionTabMarkState, ChatTabNestedSession};
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/ask-dock.json")).unwrap()
    }

    #[test]
    fn spec_parses() {
        assert_eq!(ASK_DOCK.copy.plan_ready, "Plan ready");
        assert_eq!(plan_options().len(), 3);
        assert_eq!(ASK_DOCK.copy.cancel, "Cancel");
    }

    #[test]
    fn title_matches_the_fixture() {
        let fixture = fixture();
        let cases = fixture["titleCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            assert_eq!(ask_dock_title(case["text"].as_str().unwrap()), case["expected"].as_str().unwrap());
        }
    }

    /// #EXP-2493: the scanners strip exactly what the regexes they replaced did.
    #[test]
    fn the_title_scanners_match_the_old_regexes() {
        let marker = regex::Regex::new(r"^(#{1,6}\s+|>\s?|[-*+]\s+|\d+[.)]\s+|\[[ xX]\]\s+)").unwrap();
        let link = regex::Regex::new(r"\[([^\]]*)\]\([^)]*\)").unwrap();
        let lines = [
            "# Title", "###### six", "####### seven", "#nospace", "> quote", ">quote", ">", "- item", "-item", "* a", "+ b",
            "1. one", "12) twelve", "1.x", "[ ] box", "[x] done", "[X]  Done", "[y] no", "[x]", "## > - [ ] nested",
            "[a](b)", "see [the plan](https://x/y) now", "[a [b](c)", "[open", "[x](no close", "[](empty)", "a](b) [c](d)e",
            "`code` **bold** __u__", "  ", "", "1.\tstep", "#\u{a0}nbsp", "- [ ] [link](u)",
        ];
        for line in lines {
            let mut old = line.to_string();
            loop {
                let next = marker.replace(&old, "").into_owned();
                if next == old {
                    break;
                }
                old = next;
            }
            let old = link.replace_all(&old, "$1").into_owned();
            let mut new = line.to_string();
            loop {
                let cut = block_marker(&new);
                if cut == 0 {
                    break;
                }
                new = new[cut..].to_string();
            }
            assert_eq!(strip_links(&new), old, "{line:?}");
        }
    }

    #[test]
    fn decision_label_matches_the_fixture() {
        let fixture = fixture();
        let cases = fixture["decisionLabelCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            assert_eq!(
                plan_decision_label(case["decision"].as_str().unwrap(), case["fresh"].as_bool().unwrap()),
                case["expected"].as_str().unwrap()
            );
        }
    }

    /// The fixture's rows carry only what the pick reads; every other row
    /// type becomes a placeholder event.
    fn session_chat_row(row: &Value) -> SessionChatRow {
        let s = |key: &str| row[key].as_str().unwrap_or_default().to_string();
        match row["type"].as_str() {
            Some("plan") => SessionChatRow::Plan {
                id: s("id"),
                session_id: s("sessionId"),
                plan: s("plan"),
                questions: Vec::new(),
                pages: Vec::new(),
                surface: None,
                decision: row["decision"].as_str().map(str::to_string),
                fresh: row["fresh"].as_bool().unwrap_or(false),
                answers: None,
                feedback: None,
                surface_data: None,
                withdrawn: None,
                withdrawn_reason: None,
                title: None,
            },
            Some("question") => SessionChatRow::Question {
                id: s("id"),
                session_id: s("sessionId"),
                question: s("question"),
                options: Vec::new(),
                custom: true,
                multi: false,
                surface: None,
                answer: row["answer"].as_str().map(str::to_string),
                answers: None,
                surface_data: None,
                answered: row["answered"].as_bool().unwrap(),
                dismissed: None,
                elicitation: None,
                withdrawn: None,
                withdrawn_reason: None,
            },
            _ => SessionChatRow::Event { id: s("id"), event: String::new(), text: String::new(), session_id: None },
        }
    }

    #[test]
    fn chat_pending_asks_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["chatCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let rows: Vec<SessionChatRow> = case["rows"].as_array().unwrap().iter().map(session_chat_row).collect();
            let names: HashMap<String, String> = serde_json::from_value(case["sessionNames"].clone()).unwrap();
            let pending = chat_pending_asks(&rows, |id| names.get(id).cloned());
            assert_eq!(serde_json::to_value(&pending).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    /// The fixture's tabs carry only what the lookup reads (`markState`
    /// is not read).
    fn tab(tab: &Value) -> ChatTab {
        let s = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_string();
        match tab["kind"].as_str() {
            Some("session") => ChatTab::Session {
                session_id: s(tab, "sessionId"),
                name: s(tab, "name"),
                mark_state: SessionTabMarkState::Idle,
                nested: tab["nested"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|item| ChatTabNestedSession {
                        session_id: s(item, "sessionId"),
                        name: s(item, "name"),
                        mark_state: SessionTabMarkState::Idle,
                        depth: item["depth"].as_u64().unwrap() as usize,
                    })
                    .collect(),
            },
            Some("add") => ChatTab::Add,
            _ => ChatTab::Conversation,
        }
    }

    #[test]
    fn chat_session_names_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["sessionNameCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let tabs: Vec<ChatTab> = case["tabs"].as_array().unwrap().iter().map(tab).collect();
            let name = chat_session_names(&tabs);
            for (id, expected) in case["lookups"].as_object().unwrap() {
                assert_eq!(name(id).as_deref(), expected.as_str(), "{} {id}", case["name"]);
            }
        }
    }

    /// The contract's tool-name rule (steer `exp_tool_row`, which depends on
    /// this crate), for the replay only.
    fn kind_of(wire: &str) -> SessionCardKind {
        [SessionCardKind::Plan, SessionCardKind::Question, SessionCardKind::Surface]
            .into_iter()
            .find(|kind| kind.wire() == wire)
            .unwrap()
    }

    #[test]
    fn session_cards_match_the_fixture() {
        let fixture = fixture();
        for case in fixture["sessionCardsCases"].as_array().unwrap() {
            let messages: Vec<MessageRow> = case["messages"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| MessageRow {
                    id: m["id"].as_str().unwrap().into(),
                    card: Some(m["card"].clone()).filter(|card| !card.is_null()),
                    answered_at: m["answeredAt"].as_str().map(str::to_string),
                    created_at: m["createdAt"].as_str().map(str::to_string),
                    ..Default::default()
                })
                .collect();
            let actual: Vec<Value> = session_cards(&messages)
                .into_iter()
                .map(|card| serde_json::json!({"id": card.id, "kind": card.kind.wire(), "waiting": card.waiting}))
                .collect();
            assert_eq!(Value::Array(actual), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn anchor_session_cards_match_the_fixture() {
        let fixture = fixture();
        for case in fixture["anchorCases"].as_array().unwrap() {
            let calls: Vec<(u64, &str, Option<&str>)> = case["feed"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| item["kind"] == "tool" && item["settled"] == true && item["failed"] != true)
                .filter_map(|item| {
                    Some((item["id"].as_u64()?, card_call_row(item["name"].as_str()?)?, item["cardId"].as_str()))
                })
                .collect();
            let cards = case["cards"].as_array().unwrap();
            let kinds: Vec<(&str, SessionCardKind, bool)> = cards
                .iter()
                .map(|card| (card["id"].as_str().unwrap(), kind_of(card["kind"].as_str().unwrap()), card["waiting"] == true))
                .collect();
            let older = case["older"] == true;
            let (anchors, unanchored, tail, held) = anchor_session_cards(&calls, &kinds, older);
            let id = |index: &usize| cards[*index]["id"].clone();
            let anchors: serde_json::Map<String, Value> = anchors
                .iter()
                .map(|(call, indices)| (call.to_string(), Value::Array(indices.iter().map(id).collect())))
                .collect();
            let actual = serde_json::json!({
                "anchors": anchors,
                "unanchored": unanchored.iter().map(id).collect::<Vec<_>>(),
                "tail": tail.iter().map(id).collect::<Vec<_>>(),
                "held": held.iter().map(id).collect::<Vec<_>>(),
            });
            assert_eq!(actual, case["expected"], "{}", case["name"]);
        }
    }
}
