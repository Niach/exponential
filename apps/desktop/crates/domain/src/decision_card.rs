//! #EXP-2293 THE DECISION CARD ×4 (`packages/domain-contract/src/decision-card.ts`'s
//! twin, iOS ExpCore `DecisionCard.swift`, Android `domain/DecisionCard.kt`):
//! a waiting plan or question pinned over the composer, paged (one step per
//! plan page, then Review), folding to the one-row DockCard. Its steps,
//! counter, footer, Review rows, counts line and title. Byte-locked by
//! `fixtures/decision-card.json` (its `$comment` is the spec); pure.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::session_tree::PlanQuestion;

const DECISION_CARD_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/decision-card.json");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DecisionCounts {
    pub pages: [String; 2],
    pub questions: [String; 2],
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
    pub counts: DecisionCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionIcons {
    pub fold: String,
    pub open_full: String,
    pub answered: String,
    pub unanswered: String,
    pub approve_menu: String,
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
    pub back: String,
    pub next: String,
    pub approve: String,
    pub request_changes: String,
    pub answer: String,
    pub dismiss: String,
    pub notes: String,
    pub review_row: String,
    pub option: String,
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

/// A step's label: the page's title, else its question's prompt, else `Page n`.
pub fn page_label(page: &DecisionPage, index: usize) -> String {
    if let Some(title) = page.title.as_deref().map(str::trim).filter(|title| !title.is_empty()) {
        return title.to_string();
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

pub fn decision_footer(kind: DecisionKind, step: i64, steps: usize) -> DecisionFooter {
    let at = clamp(step, steps);
    let last = at + 1 >= steps;
    let (secondary, primary) = match kind {
        DecisionKind::Question => (DecisionSecondary::Dismiss, DecisionPrimary::Answer),
        DecisionKind::Plan => (DecisionSecondary::RequestChanges, DecisionPrimary::Approve),
    };
    DecisionFooter {
        back: at > 0,
        secondary: last.then_some(secondary),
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

/// The card's title: the first page's title, else the plan's first plain line.
pub fn plan_title(pages: &[DecisionPage], plan: &str) -> String {
    match pages.first().and_then(|page| page.title.as_deref()).map(str::trim).filter(|title| !title.is_empty()) {
        Some(title) => title.to_string(),
        None => crate::ask_dock::ask_dock_title(plan),
    }
}

/// THE pages of a card (#EXP-2294 `planPages`). THE ONE SWAP POINT: until
/// planPages lands in this crate this is the legacy rule: the plan text split
/// at `## ` headings (outside fences; each section a page, its heading =
/// title; prose before the first heading = an untitled page, its leading
/// `# ` title line dropped), then one page per question. A question card =
/// [`question_pages`].
pub fn card_pages(plan: &str, questions: &[PlanQuestion]) -> Vec<DecisionPage> {
    let mut pages: Vec<DecisionPage> = Vec::new();
    let mut title: Option<String> = None;
    let mut lines: Vec<&str> = Vec::new();
    let mut fenced = false;
    let mut first = true;
    let flush = |pages: &mut Vec<DecisionPage>, title: Option<String>, lines: &mut Vec<&str>, first: bool| {
        let mut body: Vec<&str> = std::mem::take(lines);
        if first && title.is_none() {
            // The preface's `# ` line is the card's title.
            if let Some(at) = body.iter().position(|line| !line.trim().is_empty()) {
                let line = body[at].trim_start();
                if line.starts_with("# ") {
                    body.remove(at);
                }
            }
        }
        let text = body.join("\n").trim().to_string();
        if title.is_none() && text.is_empty() {
            return;
        }
        pages.push(DecisionPage { title, text: (!text.is_empty()).then_some(text), pictures: Vec::new(), question: None });
    };
    for line in plan.split('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
        }
        if !fenced {
            if let Some(heading) = trimmed.strip_prefix("## ") {
                flush(&mut pages, title.take(), &mut lines, first);
                first = false;
                let heading = heading.trim().trim_end_matches('#').trim();
                title = Some(heading.to_string());
                continue;
            }
        }
        lines.push(line);
    }
    flush(&mut pages, title, &mut lines, first);
    pages.extend(questions.iter().map(|question| DecisionPage {
        title: None,
        text: None,
        pictures: Vec::new(),
        question: Some(DecisionPageQuestion { id: question.id.clone(), prompt: question.prompt.clone() }),
    }));
    pages
}

/// THE counts line of a synced plan card (`{plan, questions}`): Needs you,
/// the inbox and eDE's rows; anything but a plan = empty.
pub fn card_counts_line(card: &serde_json::Value) -> String {
    if card.get("kind").and_then(serde_json::Value::as_str) != Some("plan") {
        return String::new();
    }
    let plan = card.get("plan").and_then(serde_json::Value::as_str).unwrap_or_default();
    decision_counts_line(&card_pages(plan, &crate::session_tree::plan_questions(card)))
}

/// #EXP-2293 (needs-you.json): a `plan` row's meta = the counts line of its
/// card (`messages` = the fold's input); question and PR rows keep theirs.
pub fn with_plan_counts(rows: &mut [crate::needs_you::NeedsYouRow], messages: &[crate::needs_you::NeedsYouMessageInput]) {
    for row in rows.iter_mut().filter(|row| row.kind == crate::needs_you::NeedsYouKind::Plan) {
        if let Some(card) = messages.iter().find(|message| message.id == row.message_id).and_then(|message| message.card.as_ref()) {
            row.meta = card_counts_line(card);
        }
    }
}

/// A question card's ONE page holding its question (`question_id` = the
/// host's key for it).
pub fn question_pages(question_id: &str, prompt: &str) -> Vec<DecisionPage> {
    vec![DecisionPage {
        title: None,
        text: None,
        pictures: Vec::new(),
        question: Some(DecisionPageQuestion { id: question_id.to_string(), prompt: prompt.to_string() }),
    }]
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
        assert_eq!(spec.test_ids.card, "decision-card");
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
            let actual = decision_footer(kind(&case["kind"]), case["step"].as_i64().unwrap(), case["steps"].as_u64().unwrap() as usize);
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
            let actual = plan_title(&pages(&case["pages"]), case["plan"].as_str().unwrap());
            assert_eq!(actual, case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn legacy_pages_split_at_sections_then_questions() {
        let question = PlanQuestion { id: "q1".into(), prompt: "Ship?".into(), multi: false, custom: true, options: Vec::new() };
        let plan = "# Reduce cold start\n\nIntro.\n\n## Where we are\n740 ms.\n```\n## not a heading\n```\n## Next\nLazy.";
        let pages = card_pages(plan, &[question]);
        let titles: Vec<Option<&str>> = pages.iter().map(|page| page.title.as_deref()).collect();
        assert_eq!(titles, [None, Some("Where we are"), Some("Next"), None]);
        assert_eq!(pages[0].text.as_deref(), Some("Intro."));
        assert!(pages[1].text.as_deref().unwrap().contains("## not a heading"));
        assert_eq!(pages[3].question.as_ref().unwrap().id, "q1");
        assert_eq!(decision_counts_line(&pages), "4 pages · 1 question");
        assert_eq!(plan_title(&pages, plan), "Reduce cold start");
        // A title alone: no untitled page.
        assert_eq!(card_pages("# Only a title", &[]).len(), 0);
    }

    #[test]
    fn a_synced_plan_card_reads_its_counts() {
        let card = serde_json::json!({"kind": "plan", "plan": "# T\n\n## One\n\n## Two", "questions": [{"id": "q", "prompt": "?", "options": [{"label": "a"}]}]});
        assert_eq!(card_counts_line(&card), "3 pages · 1 question");
        assert_eq!(card_counts_line(&serde_json::json!({"kind": "question", "question": "?"})), "");
    }
}
