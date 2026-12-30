//! #EXP-2293 THE DECISION CARD ×4 (`packages/domain-contract/src/decision-card.ts`'s
//! twin, iOS ExpCore `DecisionCard.swift`, Android `domain/DecisionCard.kt`):
//! a waiting plan or question pinned over the composer, paged (one step per
//! plan page, then Review), folding to the one-row DockCard. Its steps,
//! counter, footer, Review rows, counts line and title. Byte-locked by
//! `fixtures/decision-card.json` (its `$comment` is the spec); pure.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};


const DECISION_CARD_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/decision-card.json");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DecisionCounts {
    pub pages: [String; 2],
    pub questions: [String; 2],
    /// #EXP-2974: the collected row's second part.
    pub plans: [String; 2],
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionCopy {
    pub needs_you: String,
    pub plan: String,
    pub question: String,
    pub separator: String,
    pub counter: String,
    pub page_n: String,
    pub review: String,
    pub not_answered: String,
    pub notes: String,
    pub notes_placeholder: String,
    pub back: String,
    pub next: String,
    pub approve: String,
    pub approve_fresh: String,
    pub request_changes: String,
    pub answer: String,
    pub dismiss: String,
    pub fold: String,
    pub open_full: String,
    /// #EXP-2779: a question's corner button in THE Needs you list.
    pub open_chat: String,
    pub counts: DecisionCounts,
    /// #EXP-2324 ATTACH: the answer fields' attach button.
    pub attach: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionIcons {
    pub fold: String,
    pub open_full: String,
    /// #EXP-2779: a question's corner button in THE Needs you list.
    pub open_chat: String,
    pub answered: String,
    pub unanswered: String,
    pub approve_menu: String,
    /// #EXP-2324 ATTACH (`ui-attach`).
    pub attach: String,
    /// #EXP-2550 INLINE ANSWER FIELD: the field's leading glyph at rest.
    pub edit: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionLayout {
    pub radius: f32,
    pub padding: f32,
    pub gap: f32,
    pub status_dot: f32,
    pub header_gap: f32,
    pub option_row_radius: f32,
    /// (vertical, horizontal).
    pub option_row_padding: [f32; 2],
    pub option_gap: f32,
    pub radio: f32,
    pub radio_dot: f32,
    pub page_dot: f32,
    pub page_dot_current: f32,
    pub page_dot_gap: f32,
    pub max_body_fraction: f32,
    /// #EXP-2326: the open headline's scroll cap (px).
    pub max_title_height: f32,
    /// #EXP-2550 INLINE ANSWER FIELD: an expanded field's lines (min, max;
    /// then it scrolls) and its expand/collapse animation (ms, ease-out).
    pub field_min_lines: u32,
    pub field_max_lines: u32,
    pub field_expand_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionTestIds {
    pub card: String,
    pub step: String,
    pub counter: String,
    pub dots: String,
    pub fold: String,
    pub open_full: String,
    /// #EXP-2779: a question's corner button in THE Needs you list.
    pub open_chat: String,
    pub back: String,
    pub next: String,
    pub approve: String,
    pub request_changes: String,
    pub answer: String,
    pub dismiss: String,
    pub notes: String,
    pub review_row: String,
    pub option: String,
    /// #EXP-2324 ATTACH: the attach button, the card's strip.
    pub attach: String,
    pub attachments: String,
    /// #EXP-2550: an answer field (the row at rest, the field expanded).
    pub answer_field: String,
    /// #EXP-2974: the collected row's Review button.
    pub collected: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionCardSpec {
    pub copy: DecisionCopy,
    pub icons: DecisionIcons,
    pub layout: DecisionLayout,
    pub test_ids: DecisionTestIds,
}

pub static DECISION_CARD: LazyLock<DecisionCardSpec> =
    LazyLock::new(|| serde_json::from_str(DECISION_CARD_JSON).expect("decision-card.json parses"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DecisionKind {
    Plan,
    Question,
}

/// A page's question (the fields the card reads; the host looks the full
/// question up by `id`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DecisionPageQuestion {
    pub id: String,
    pub prompt: String,
}

/// One page of a card (planPages, #EXP-2294).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct DecisionPage {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    /// Picture labels.
    #[serde(default)]
    pub pictures: Vec<String>,
    /// #EXP-2374: the page's own genUI view (raw `{version, root, data?}`).
    #[serde(default)]
    pub surface: Option<serde_json::Value>,
    #[serde(default)]
    pub question: Option<DecisionPageQuestion>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DecisionStepKind {
    Page,
    Review,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionStep {
    pub kind: DecisionStepKind,
    pub index: usize,
    pub label: String,
    pub question_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DecisionSecondary {
    RequestChanges,
    Dismiss,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DecisionPrimary {
    Next,
    Approve,
    Answer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DecisionFooter {
    pub back: bool,
    pub secondary: Option<DecisionSecondary>,
    pub primary: DecisionPrimary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionReviewRow {
    pub question_id: String,
    /// The step (page index) holding the question.
    pub step: usize,
    pub prompt: String,
    /// The picked labels joined, else `None` (`copy.notAnswered`).
    pub answer: Option<String>,
}

fn fill(template: &str, values: &[(&str, String)]) -> String {
    let mut out = template.to_string();
    for (key, value) in values {
        out = out.replace(&format!("{{{key}}}"), value);
    }
    out
}

/// #EXP-2627: a title opening with its own step number (`1 · Idee` on
/// step 1) reads without it: digits, optional spaces, one of `·.):-`, then
/// whitespace and the rest.
fn without_own_ordinal(title: &str, index: usize) -> &str {
    let digits = title.len() - title.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || title[..digits].parse::<usize>().ok() != Some(index + 1) {
        return title;
    }
    let rest = title[digits..].trim_start();
    let Some(sep) = rest.chars().next().filter(|c| matches!(c, '·' | '.' | ')' | ':' | '-')) else {
        return title;
    };
    let after = &rest[sep.len_utf8()..];
    let body = after.trim_start();
    if body.len() == after.len() || body.is_empty() {
        return title;
    }
    body
}

/// A step's label: the page's title (without its own ordinal), else its
/// question's prompt, else `Page n`.
pub fn page_label(page: &DecisionPage, index: usize) -> String {
    if let Some(title) = page.title.as_deref().map(str::trim).filter(|title| !title.is_empty()) {
        return without_own_ordinal(title, index).to_string();
    }
    if let Some(prompt) = page.question.as_ref().map(|question| question.prompt.trim()).filter(|prompt| !prompt.is_empty()) {
        return prompt.to_string();
    }
    fill(&DECISION_CARD.copy.page_n, &[("n", (index + 1).to_string())])
}

/// One `page` step per page, then (a plan) the `review` step.
pub fn decision_steps(kind: DecisionKind, pages: &[DecisionPage]) -> Vec<DecisionStep> {
    let mut steps: Vec<DecisionStep> = pages
        .iter()
        .enumerate()
        .map(|(index, page)| DecisionStep {
            kind: DecisionStepKind::Page,
            index,
            label: page_label(page, index),
            question_id: page.question.as_ref().map(|question| question.id.clone()),
        })
        .collect();
    if kind == DecisionKind::Plan {
        steps.push(DecisionStep {
            kind: DecisionStepKind::Review,
            index: steps.len(),
            label: DECISION_CARD.copy.review.clone(),
            question_id: None,
        });
    }
    steps
}

fn counted(n: usize, [one, many]: &[String; 2]) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// THE `N pages · M questions` line.
pub fn decision_counts_line(pages: &[DecisionPage]) -> String {
    let copy = &DECISION_CARD.copy;
    let questions = pages.iter().filter(|page| page.question.is_some()).count();
    let mut parts: Vec<String> = Vec::new();
    if pages.len() > 1 {
        parts.push(counted(pages.len(), &copy.counts.pages));
    }
    if questions > 0 {
        parts.push(counted(questions, &copy.counts.questions));
    }
    parts.join(&copy.separator)
}

fn clamp(step: i64, steps: usize) -> usize {
    step.clamp(0, steps.saturating_sub(1) as i64) as usize
}

/// The header's `n / m`, `None` with one step.
pub fn decision_counter(step: i64, steps: usize) -> Option<String> {
    if steps <= 1 {
        return None;
    }
    Some(fill(&DECISION_CARD.copy.counter, &[("n", (clamp(step, steps) + 1).to_string()), ("m", steps.to_string())]))
}

/// `list` (#EXP-2779): the card as THE Needs you list's entry, where a
/// plan's first step dismisses too.
pub fn decision_footer(kind: DecisionKind, step: i64, steps: usize, list: bool) -> DecisionFooter {
    let at = clamp(step, steps);
    let last = at + 1 >= steps;
    let (secondary, primary) = match kind {
        DecisionKind::Question => (DecisionSecondary::Dismiss, DecisionPrimary::Answer),
        DecisionKind::Plan => (DecisionSecondary::RequestChanges, DecisionPrimary::Approve),
    };
    DecisionFooter {
        back: at > 0,
        secondary: if last {
            Some(secondary)
        } else {
            (list && at == 0 && kind == DecisionKind::Plan).then_some(DecisionSecondary::Dismiss)
        },
        primary: if last { primary } else { DecisionPrimary::Next },
    }
}

/// Review's rows: every question in page order with its answer.
pub fn review_rows(pages: &[DecisionPage], answers: &BTreeMap<String, Vec<String>>) -> Vec<DecisionReviewRow> {
    pages
        .iter()
        .enumerate()
        .filter_map(|(step, page)| {
            let question = page.question.as_ref()?;
            let labels: Vec<&str> = answers
                .get(&question.id)
                .map(|labels| labels.iter().map(|label| label.trim()).filter(|label| !label.is_empty()).collect())
                .unwrap_or_default();
            Some(DecisionReviewRow {
                question_id: question.id.clone(),
                step,
                prompt: question.prompt.clone(),
                answer: (!labels.is_empty()).then(|| labels.join(", ")),
            })
        })
        .collect()
}

/// The card's title: the first page's title, else the first plain line of
/// the first page with text (#EXP-2296: no stored `plan` markdown).
pub fn plan_title(pages: &[DecisionPage]) -> String {
    if let Some(title) = pages.first().and_then(|page| page.title.as_deref()).map(str::trim).filter(|title| !title.is_empty()) {
        return title.to_string();
    }
    let text = pages.iter().filter_map(|page| page.text.as_deref()).find(|text| !text.trim().is_empty()).unwrap_or_default();
    crate::ask_dock::ask_dock_title(text)
}

/// #EXP-2327: a plan card's title (the card and the plan page heading,
/// `cardTitleCases`): the card's own title, else [`plan_title`].
pub fn plan_card_title(title: Option<&str>, pages: &[DecisionPage]) -> String {
    match title.map(str::trim).filter(|title| !title.is_empty()) {
        Some(title) => title.to_string(),
        None => plan_title(pages),
    }
}

/// #EXP-2333: the page dots (`dotsCases`): more than one step, and on a
/// phone never beside a secondary (the counter says where).
pub fn footer_dots(kind: DecisionKind, step: i64, steps: usize, phone: bool) -> bool {
    steps > 1 && !(phone && decision_footer(kind, step, steps, false).secondary.is_some())
}

/// #EXP-2326 THE HEADLINE of a card (decision-card.json `headlineCases`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionHeadline {
    pub text: String,
    /// `None` = wrapped over as many lines as it takes.
    pub lines: Option<u32>,
    /// A question's prompt renders as markdown; a plan's title stays plain.
    pub markdown: bool,
    /// The open headline's scroll cap (`layout.maxTitleHeight`).
    pub max_height: Option<f32>,
}

/// THE headline: open = the whole title wrapped (a question's prompt as
/// markdown) under `layout.maxTitleHeight`; folded = one plain line.
pub fn decision_headline(kind: DecisionKind, title: &str, folded: bool) -> DecisionHeadline {
    if folded {
        let first = crate::ask_dock::ask_dock_title(title);
        let text = if first.is_empty() { title.trim().to_string() } else { first };
        return DecisionHeadline { text, lines: Some(1), markdown: false, max_height: None };
    }
    DecisionHeadline {
        text: title.trim().to_string(),
        lines: None,
        markdown: kind == DecisionKind::Question,
        max_height: Some(DECISION_CARD.layout.max_title_height),
    }
}

impl From<&crate::plan_card::PlanPage> for DecisionPage {
    fn from(page: &crate::plan_card::PlanPage) -> Self {
        DecisionPage {
            title: page.title.clone(),
            text: page.text.clone(),
            pictures: page.pictures.clone(),
            surface: page.surface.clone(),
            question: page.question.as_ref().map(|question| DecisionPageQuestion { id: question.id.clone(), prompt: question.prompt.clone() }),
        }
    }
}

/// THE pages of a card (#EXP-2294 `planPages`, plan-card.json): stored
/// `pages` (a pre-pages sealed card: its permanent sealed fallback); a
/// question card = ONE page.
pub fn decision_pages(card: &serde_json::Value) -> Vec<DecisionPage> {
    titled_pages(crate::plan_card::plan_pages(card).iter().map(DecisionPage::from).collect())
}

/// An untitled FIRST page whose text opens with a `# ` h1 line takes that
/// h1 as its title and drops the line (decision-card.json); an h1 with
/// nothing under it stays a titled page (web, iOS and Android alike).
pub fn titled_pages(mut pages: Vec<DecisionPage>) -> Vec<DecisionPage> {
    let Some(first) = pages.first_mut() else { return pages };
    if first.title.as_deref().is_some_and(|title| !title.trim().is_empty()) {
        return pages;
    }
    let Some(text) = first.text.clone() else { return pages };
    let trimmed = text.trim_start();
    let (line, rest) = trimmed.split_once('\n').unwrap_or((trimmed, ""));
    if let Some(h1) = line.strip_prefix("# ") {
        let h1 = h1.trim().trim_end_matches('#').trim();
        if !h1.is_empty() {
            first.title = Some(h1.to_string());
            let rest = rest.trim();
            first.text = (!rest.is_empty()).then(|| rest.to_string());
        }
    }
    pages
}

/// THE counts line of a plan card as a digest carries it (needs-you.json
/// HOST rule): `decisionCountsLine` over `pageCount` pages, the first
/// `questionCount` of them asking; a card without `pageCount` = the
/// questions part alone (#EXP-2296: counted by `plan_questions`). Anything
/// but a plan = empty.
pub fn card_counts_line(card: &serde_json::Value) -> String {
    use serde_json::Value;
    if card.get("kind").and_then(Value::as_str) != Some("plan") {
        return String::new();
    }
    let questions = card
        .get("questionCount")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or_else(|| crate::plan_card::plan_questions(card).len());
    let count = card.get("pageCount").and_then(Value::as_u64).map(|n| n as usize);
    let pages: Vec<DecisionPage> = (0..count.unwrap_or(0))
        .map(|at| DecisionPage {
            question: (at < questions).then(|| DecisionPageQuestion { id: format!("q{at}"), prompt: String::new() }),
            ..DecisionPage::default()
        })
        .collect();
    match count {
        Some(_) => decision_counts_line(&pages),
        // No page count: the questions part alone.
        None if questions > 0 => counted(questions, &DECISION_CARD.copy.counts.questions),
        None => String::new(),
    }
}

/// #EXP-2293 (needs-you.json): a `plan` row's meta = the counts line of its
/// card (`messages` = the fold's input); question rows keep theirs.
pub fn with_plan_counts(rows: &mut [crate::needs_you::NeedsYouRow], messages: &[crate::needs_you::NeedsYouMessageInput]) {
    for row in rows.iter_mut().filter(|row| row.kind == crate::needs_you::NeedsYouKind::Plan) {
        if let Some(card) = messages.iter().find(|message| message.id == row.message_id).and_then(|message| message.card.as_ref()) {
            row.meta = card_counts_line(card);
        }
    }
}

/// #EXP-2974 ARRIVALS WHILE READING: what [`decision_arrivals`] reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrivingAsk<'a> {
    pub id: &'a str,
    /// Epoch ms.
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct DecisionArrivalsInput<'a> {
    /// The band's waiting asks, oldest first.
    pub asks: &'a [ArrivingAsk<'a>],
    /// When this view opened: an older ask was already waiting.
    pub opened_at: i64,
    /// Every ask id the last pass saw.
    pub previous: &'a [String],
    pub collected: &'a [String],
    pub front: Option<&'a str>,
    /// The feed's follow state (chats.json FOLLOW).
    pub following: bool,
    /// The open card is being filled in.
    pub editing: bool,
    /// The card a link, a push or a press asks for.
    pub open: Option<&'a str>,
    /// The collected row was pressed.
    pub review: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionArrivals {
    /// The asks in the collected row, oldest first.
    pub collected: Vec<String>,
    /// The front ask; `None` = the newest one outside `collected`.
    pub front: Option<String>,
}

/// What an arriving ask does: opens in front while the feed follows its
/// tail, joins THE collected row while the reader is off it.
pub fn decision_arrivals(input: DecisionArrivalsInput<'_>) -> DecisionArrivals {
    let held = |id: &str| input.collected.iter().any(|one| one == id);
    let fresh = |ask: &ArrivingAsk<'_>| !held(ask.id) && ask.created_at >= input.opened_at && !input.previous.iter().any(|one| one == ask.id);
    let here = |id: &str| input.asks.iter().any(|ask| ask.id == id);
    let waiting: Vec<String> = input.asks.iter().filter(|ask| held(ask.id) || fresh(ask)).map(|ask| ask.id.to_string()).collect();
    let front = input.front.filter(|id| here(id)).map(str::to_string);
    if let Some(open) = input.open.filter(|id| here(id)) {
        let collected = if input.following { Vec::new() } else { waiting.into_iter().filter(|id| id != open).collect() };
        return DecisionArrivals { collected, front: Some(open.to_string()) };
    }
    if input.review && !waiting.is_empty() {
        return DecisionArrivals { collected: Vec::new(), front: waiting.last().cloned() };
    }
    if !input.following {
        return DecisionArrivals { collected: waiting, front };
    }
    if waiting.is_empty() {
        return DecisionArrivals { collected: Vec::new(), front };
    }
    let keeps = input.editing && !input.asks.iter().any(fresh);
    let current = || front.clone().or_else(|| input.asks.iter().rev().find(|ask| !waiting.iter().any(|id| id == ask.id)).map(|ask| ask.id.to_string()));
    DecisionArrivals { collected: Vec::new(), front: if keeps { current() } else { None } }
}

/// THE collected row's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CollectedRow {
    pub icon: String,
    pub label: String,
    pub title: String,
}

/// The collected row of `asks` (kind + title, oldest first); `None` = no row.
pub fn collected_row(asks: &[(DecisionKind, String)]) -> Option<CollectedRow> {
    let (kind, title) = asks.last()?;
    let copy = &DECISION_CARD.copy;
    let icons = &crate::dock::DOCK.icons;
    let parts: Vec<String> = [(DecisionKind::Question, &copy.counts.questions), (DecisionKind::Plan, &copy.counts.plans)]
        .into_iter()
        .filter_map(|(kind, words)| {
            let n = asks.iter().filter(|(one, _)| *one == kind).count();
            (n > 0).then(|| counted(n, words))
        })
        .collect();
    Some(CollectedRow {
        icon: if *kind == DecisionKind::Plan { icons.plan.clone() } else { icons.question.clone() },
        label: parts.join(&copy.separator),
        title: decision_headline(*kind, title, true).text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(DECISION_CARD_JSON).unwrap()
    }

    fn pages(value: &Value) -> Vec<DecisionPage> {
        serde_json::from_value(value.clone()).unwrap()
    }

    fn kind(value: &Value) -> DecisionKind {
        serde_json::from_value(value.clone()).unwrap()
    }

    #[test]
    fn spec_parses() {
        let spec = &*DECISION_CARD;
        assert_eq!(spec.copy.needs_you, "Needs you");
        assert_eq!(spec.icons.fold, "ui-chevron-down");
        assert_eq!(spec.layout.radio_dot, 8.);
        assert_eq!(spec.layout.option_row_padding, [6., 10.]);
        assert_eq!(spec.layout.max_title_height, 160.);
        assert_eq!(spec.test_ids.card, "decision-card");
        // #EXP-2550 INLINE ANSWER FIELD.
        assert_eq!(spec.icons.edit, "ui-edit");
        assert_eq!((spec.layout.field_min_lines, spec.layout.field_max_lines, spec.layout.field_expand_ms), (3, 8, 180));
        assert_eq!(spec.test_ids.answer_field, "decision-card-answer-field");
    }

    #[test]
    fn steps_match_the_fixture() {
        for case in fixture()["stepsCases"].as_array().unwrap() {
            let actual = serde_json::to_value(decision_steps(kind(&case["kind"]), &pages(&case["pages"]))).unwrap();
            assert_eq!(actual, case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn counts_match_the_fixture() {
        for case in fixture()["countsCases"].as_array().unwrap() {
            assert_eq!(decision_counts_line(&pages(&case["pages"])), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn counter_matches_the_fixture() {
        for case in fixture()["counterCases"].as_array().unwrap() {
            let actual = decision_counter(case["step"].as_i64().unwrap(), case["steps"].as_u64().unwrap() as usize);
            assert_eq!(serde_json::to_value(actual).unwrap(), case["expected"], "{case}");
        }
    }

    #[test]
    fn footer_matches_the_fixture() {
        for case in fixture()["footerCases"].as_array().unwrap() {
            let actual = decision_footer(kind(&case["kind"]), case["step"].as_i64().unwrap(), case["steps"].as_u64().unwrap() as usize, false);
            assert_eq!(serde_json::to_value(actual).unwrap(), case["expected"], "{}", case["name"]);
        }
        for case in fixture()["listFooterCases"].as_array().unwrap() {
            let actual = decision_footer(kind(&case["kind"]), case["step"].as_i64().unwrap(), case["steps"].as_u64().unwrap() as usize, true);
            assert_eq!(serde_json::to_value(actual).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn review_matches_the_fixture() {
        for case in fixture()["reviewCases"].as_array().unwrap() {
            let answers: BTreeMap<String, Vec<String>> = serde_json::from_value(case["answers"].clone()).unwrap();
            let actual = serde_json::to_value(review_rows(&pages(&case["pages"]), &answers)).unwrap();
            assert_eq!(actual, case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn title_matches_the_fixture() {
        for case in fixture()["titleCases"].as_array().unwrap() {
            let actual = plan_title(&pages(&case["pages"]));
            assert_eq!(actual, case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn card_title_matches_the_fixture() {
        for case in fixture()["cardTitleCases"].as_array().unwrap() {
            let actual = plan_card_title(case["title"].as_str(), &pages(&case["pages"]));
            assert_eq!(actual, case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn dots_match_the_fixture() {
        for case in fixture()["dotsCases"].as_array().unwrap() {
            let actual = footer_dots(
                kind(&case["kind"]),
                case["step"].as_i64().unwrap(),
                case["steps"].as_u64().unwrap() as usize,
                case["phone"].as_bool().unwrap(),
            );
            assert_eq!(actual, case["expected"].as_bool().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn headline_matches_the_fixture() {
        for case in fixture()["headlineCases"].as_array().unwrap() {
            let actual = decision_headline(kind(&case["kind"]), case["title"].as_str().unwrap(), case["folded"].as_bool().unwrap());
            // The whole expected value (parsed: the fixture's `160` = 160.0 px).
            let expected: DecisionHeadline = serde_json::from_value(case["expected"].clone()).unwrap();
            assert_eq!(actual, expected, "{}", case["name"]);
        }
    }

    #[test]
    fn arrivals_match_the_fixture() {
        let fixture = fixture();
        for case in fixture["arrivalCases"].as_array().unwrap() {
            let input = &case["input"];
            let ids = |key: &str| serde_json::from_value::<Vec<String>>(input[key].clone()).unwrap();
            let (previous, collected) = (ids("previous"), ids("collected"));
            let asks: Vec<ArrivingAsk> = input["asks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|ask| ArrivingAsk { id: ask["id"].as_str().unwrap(), created_at: ask["createdAt"].as_i64().unwrap() })
                .collect();
            let actual = decision_arrivals(DecisionArrivalsInput {
                asks: &asks,
                opened_at: input["openedAt"].as_i64().unwrap(),
                previous: &previous,
                collected: &collected,
                front: input["front"].as_str(),
                following: input["following"].as_bool().unwrap(),
                editing: input["editing"].as_bool().unwrap(),
                open: input["open"].as_str(),
                review: input["review"].as_bool().unwrap(),
            });
            assert_eq!(serde_json::to_value(actual).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn collected_rows_match_the_fixture() {
        for case in fixture()["collectedCases"].as_array().unwrap() {
            let asks: Vec<(DecisionKind, String)> =
                case["asks"].as_array().unwrap().iter().map(|ask| (kind(&ask["kind"]), ask["title"].as_str().unwrap().to_string())).collect();
            assert_eq!(serde_json::to_value(collected_row(&asks)).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn the_first_pages_h1_is_its_title() {
        let pages = decision_pages(&serde_json::json!({"kind": "plan", "pages": [{"text": "# Lazy-load it\n\nIntro."}, {"title": "Next", "text": "More."}]}));
        assert_eq!(pages[0].title.as_deref(), Some("Lazy-load it"));
        assert_eq!(pages[0].text.as_deref(), Some("Intro."));
        let alone = decision_pages(&serde_json::json!({"kind": "plan", "pages": [{"text": "# Only"}, {"title": "Next", "text": "More."}]}));
        assert_eq!(alone.len(), 2, "the h1 alone stays a titled page");
        assert_eq!(alone[0].title.as_deref(), Some("Only"));
        assert_eq!(alone[0].text, None);
    }

    #[test]
    fn a_synced_plan_card_reads_its_counts() {
        let card = serde_json::json!({"kind": "plan", "plan": "x", "pageCount": 4, "questionCount": 2});
        assert_eq!(card_counts_line(&card), "4 pages · 2 questions");
        assert_eq!(card_counts_line(&serde_json::json!({"kind": "plan", "pageCount": 1, "questionCount": 1})), "1 question");
        assert_eq!(card_counts_line(&serde_json::json!({"kind": "plan", "pageCount": 3, "questionCount": 0})), "3 pages");
        // A card without counts: the questions part alone (a pre-pages sealed card too).
        let legacy = serde_json::json!({"kind": "plan", "plan": "# T\n\n## One\n\n## Two", "questions": [{"id": "q", "prompt": "?"}]});
        assert_eq!(card_counts_line(&legacy), "1 question");
        let paged = serde_json::json!({"kind": "plan", "pages": [{"text": "T"}, {"question": {"id": "q", "prompt": "?", "options": []}}]});
        assert_eq!(card_counts_line(&paged), "1 question");
        assert_eq!(card_counts_line(&serde_json::json!({"kind": "plan", "plan": "x"})), "");
        assert_eq!(card_counts_line(&serde_json::json!({"kind": "question", "question": "?"})), "");
    }
}
