//! EXP-1280 custom plan mode: THE plan / question card's behaviour ×4
//! (`packages/domain-contract/src/plan-card.ts`'s twin, iOS ExpCore
//! `PlanCard.swift`, Android `domain/PlanCard.kt`). Byte-locked by
//! `fixtures/plan-card.json` (its `$comment` = the render rules); pure.
//!
//! Public API (the device pickup + the desktop UI):
//! * [`answer_text`]: the text the agent reads as its next turn once a card
//!   is answered (the device delivers it);
//! * [`answer_issue`]: why an answer cannot be sent yet ([`AnswerIssue`],
//!   its words = [`AnswerIssue::copy`]);
//! * [`resolve_upload`]: the card once a picture upload landed;
//! * [`picture_for`]: the attachment a picture label resolved to;
//! * [`option_rows`]: text-only options = the option list, any picture =
//!   tiles ([`OptionRows`]);
//! * [`stable_json`]: compact JSON with sorted keys at every depth;
//! * [`PLAN_CARD`]: the copy, test ids, tile geometry and answer-text
//!   templates ([`PlanCardSpec`]).
//!
//! Cards are read as `serde_json::Value` (the stored `messages.card` jsonb),
//! tolerant of missing/null fields exactly like the TS reference.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

runtime_fixture! { const PLAN_CARD_JSON = "plan-card.json"; }

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AnswerIssueCopy {
    pub decision: String,
    pub missing: String,
    pub multi: String,
    pub unknown: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanCardCopy {
    pub answers: String,
    pub feedback: String,
    pub choose_one: String,
    pub choose_any: String,
    pub custom: String,
    pub surface: String,
    pub answer: String,
    /// A closed card's caption.
    pub answered: String,
    /// The in-flight caption while the answer posts.
    pub answering: String,
    /// The answered card's ONE feedback line (`{feedback}`).
    pub feedback_line: String,
    pub specimen: PlanCardSpecimenCopy,
    pub answer_issues: AnswerIssueCopy,
    pub plan_mode_gate: String,
    /// #EXP-2324: an answer over its own caps (the server's refusal too;
    /// the strip's toast ×4, #EXP-2900).
    pub answer_attachments_limit: String,
    pub propose_next: String,
    /// NEW-6: the stepper's step line (`{n}` 1-based, `{m}` the count).
    pub step_label: String,
    pub back: String,
    pub next: String,
    /// NEW-6: the decision block's prompt.
    pub decide: String,
    /// N-12: the footer's way back out of the feedback field.
    pub cancel: String,
    /// #EXP-2331: a pinned surface's caption (`{name}`, `{version}`).
    pub surface_with: String,
}

impl PlanCardCopy {
    /// `feedback_line` with `{feedback}` filled in.
    pub fn feedback_line(&self, feedback: &str) -> String {
        self.feedback_line.replace("{feedback}", feedback)
    }

    /// `step_label` for step `n` (1-based) of `m`.
    pub fn step_label(&self, n: usize, m: usize) -> String {
        self.step_label.replace("{n}", &n.to_string()).replace("{m}", &m.to_string())
    }
}

/// The styleguide entry's captions ×4.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PlanCardSpecimenCopy {
    pub pending: String,
    pub answered: String,
    pub approved: String,
    /// #EXP-1561: a dismissed question and plan.
    pub dismissed: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanCardTestIds {
    pub card: String,
    pub question: String,
    pub option: String,
    pub tile: String,
    pub custom: String,
    pub surface: String,
    pub feedback: String,
    pub issue: String,
    pub step: String,
    pub step_back: String,
    pub step_next: String,
    pub decision: String,
}

/// NEW-6 (N-1): a PENDING card with `min_questions`+ questions shows one
/// question at a time (Back / Next `button_gap` apart; the last step carries
/// the decision block).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanCardStepper {
    pub min_questions: usize,
    pub button_gap: f32,
}

impl PlanCardStepper {
    /// Whether a pending card with `questions` questions steps through them.
    pub fn steps(&self, questions: usize) -> bool {
        questions >= self.min_questions
    }
}

/// The picture tiles' geometry (px, `picture_aspect` = w / h).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanCardTiles {
    pub columns: u32,
    pub phone_columns: u32,
    pub gap: f32,
    pub picture_aspect: f32,
    pub radius: f32,
    pub selected_ring: f32,
    pub padding: f32,
    pub picture_radius: f32,
    /// The tile's border width.
    pub stroke: f32,
    /// The `editor-image` placeholder glyph size (drawn at 0.6).
    pub placeholder_glyph: f32,
    /// Picture → label and label → description.
    pub label_gap: f32,
    /// A closed card's unpicked tiles.
    pub inert_opacity: f32,
}

/// The rest of the card's geometry (px; `heading_scale` × the body size).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanCardCard {
    pub picture_radius: f32,
    pub picture_stroke: f32,
    pub surface_radius: f32,
    pub surface_padding: f32,
    pub surface_label_gap: f32,
    pub block_gap: f32,
    pub block_inner_gap: f32,
    pub options_gap: f32,
    pub row_min_height: f32,
    pub row_radius: f32,
    pub field_min_height: f32,
    pub inert_opacity: f32,
    pub list_indent: f32,
    pub heading_scale: f32,
}

/// The answer text's templates (`{plan}`, `{prompt}`, `{answer}`, …).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanCardAnswerText {
    pub approved: String,
    pub approved_fresh: String,
    pub rejected: String,
    pub answers: String,
    pub answer_line: String,
    pub feedback: String,
    pub surface_data: String,
    pub question: String,
    pub joiner: String,
    /// #EXP-1561: a dismissed question (`{question}`).
    pub dismissed_question: String,
    /// #EXP-1561: a dismissed plan.
    pub dismissed_plan: String,
    /// #EXP-2324: one picture of the answer (`{id}`).
    pub attachment_image: String,
    /// #EXP-2324: one file of the answer (`{name}`, `{id}`).
    pub attachment_file: String,
}

/// `fixtures/plan-card.json` minus its cases.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanCardSpec {
    pub copy: PlanCardCopy,
    pub test_ids: PlanCardTestIds,
    pub tiles: PlanCardTiles,
    pub card: PlanCardCard,
    pub upload_scheme: String,
    pub answer_text: PlanCardAnswerText,
    pub stepper: PlanCardStepper,
    pub answer_attachments_caps: AnswerAttachmentsCaps,
}

/// #EXP-2324 `answerAttachmentsCaps`: an answer's pictures and files, each
/// capped on its own (NOT the composer's shared message cap, #EXP-2900).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct AnswerAttachmentsCaps {
    pub images: usize,
    pub files: usize,
}

/// The cap an answer's strip stages under (`PLAN_CARD.answer_attachments_caps`).
pub fn answer_attachment_caps() -> crate::composer_attachments::AttachmentCaps {
    let caps = PLAN_CARD.answer_attachments_caps;
    crate::composer_attachments::AttachmentCaps::Split { images: caps.images, files: caps.files }
}

/// The card's copy, test ids, tile geometry and answer-text templates.
pub static PLAN_CARD: LazyLock<PlanCardSpec> =
    LazyLock::new(|| serde_json::from_str(PLAN_CARD_JSON).expect("plan-card.json parses"));

/// The stepper (`PLAN_CARD.stepper`).
pub fn stepper() -> &'static PlanCardStepper {
    &PLAN_CARD.stepper
}

/// The card's copy (`PLAN_CARD.copy`).
pub fn copy() -> &'static PlanCardCopy {
    &PLAN_CARD.copy
}

/// The tile geometry (`PLAN_CARD.tiles`).
pub fn tiles() -> &'static PlanCardTiles {
    &PLAN_CARD.tiles
}

/// The card geometry (`PLAN_CARD.card`).
pub fn card() -> &'static PlanCardCard {
    &PLAN_CARD.card
}

/// The test ids (`PLAN_CARD.test_ids`).
pub fn test_ids() -> &'static PlanCardTestIds {
    &PLAN_CARD.test_ids
}

/// Why an answer cannot be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerIssue {
    /// A plan needs a decision.
    Decision,
    /// Approving needs every question answered (a question card: an answer).
    Missing,
    /// A single-choice question takes one answer.
    Multi,
    /// Without `custom`, every answer must be an option (or the question is unknown).
    Unknown,
}

impl AnswerIssue {
    /// The fixture key (`decision` | `missing` | `multi` | `unknown`).
    pub fn key(self) -> &'static str {
        match self {
            AnswerIssue::Decision => "decision",
            AnswerIssue::Missing => "missing",
            AnswerIssue::Multi => "multi",
            AnswerIssue::Unknown => "unknown",
        }
    }

    /// The words under the button (`copy.answerIssues`).
    pub fn copy(self) -> &'static str {
        let issues = &PLAN_CARD.copy.answer_issues;
        match self {
            AnswerIssue::Decision => &issues.decision,
            AnswerIssue::Missing => &issues.missing,
            AnswerIssue::Multi => &issues.multi,
            AnswerIssue::Unknown => &issues.unknown,
        }
    }
}

/// A person's answer in progress (`sessions.answer`'s input).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CardAnswerInput {
    /// A question card's free text (used when `answers` is not a list).
    pub answer: Option<String>,
    /// A plan: `{questionId: labels}`; a question card: labels.
    pub answers: Option<CardAnswers>,
    /// `approved` | `rejected` (plans).
    pub decision: Option<String>,
    pub fresh: Option<bool>,
    pub feedback: Option<String>,
    pub surface_data: Option<Value>,
}

/// The two shapes of `answers`.
#[derive(Debug, Clone, PartialEq)]
pub enum CardAnswers {
    /// A plan card's picks, by question id.
    ByQuestion(BTreeMap<String, Vec<String>>),
    /// A question card's picked labels.
    Labels(Vec<String>),
}

impl CardAnswerInput {
    /// Reads the fixture/wire shape (`{answer?, answers?, decision?, …}`).
    pub fn from_json(value: &Value) -> Self {
        let answers = match value.get("answers") {
            Some(Value::Array(items)) => Some(CardAnswers::Labels(strings(items))),
            Some(Value::Object(map)) => Some(CardAnswers::ByQuestion(
                map.iter()
                    .map(|(key, inner)| (key.clone(), inner.as_array().map(|a| strings(a)).unwrap_or_default()))
                    .collect(),
            )),
            _ => None,
        };
        CardAnswerInput {
            answer: value.get("answer").and_then(Value::as_str).map(str::to_owned),
            answers,
            decision: value.get("decision").and_then(Value::as_str).map(str::to_owned),
            fresh: value.get("fresh").and_then(Value::as_bool),
            feedback: value.get("feedback").and_then(Value::as_str).map(str::to_owned),
            surface_data: value.get("surfaceData").filter(|v| !v.is_null()).cloned(),
        }
    }
}

fn strings(items: &[Value]) -> Vec<String> {
    items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect()
}

fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn array_field<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn trimmed_picks(labels: &[String]) -> Vec<String> {
    labels.iter().map(|label| label.trim().to_owned()).filter(|label| !label.is_empty()).collect()
}

/// EXP-1458: the card with its answer in it: the twin of the server's
/// `answeredCard` (apps/web `lib/sessions/card-answer.ts`). A sealed card's
/// answer is re-sealed whole by the writer, so the writer builds it: a
/// question gets `answer` + `answers` (+ `surfaceData`), a plan `decision`,
/// `fresh`, `feedback` (+ `answers`, `surfaceData`). `None` = not a
/// question/plan card.
pub fn answered_card(card: &Value, input: &CardAnswerInput) -> Option<Value> {
    let kind = str_field(card, "kind")?;
    if kind != "question" && kind != "plan" {
        return None;
    }
    let mut out = card.as_object()?.clone();
    if let Some(data) = &input.surface_data {
        out.insert("surfaceData".into(), data.clone());
    }
    if kind == "question" {
        let labels = match &input.answers {
            Some(CardAnswers::Labels(labels)) => trimmed_picks(labels),
            _ => Vec::new(),
        };
        let (answer, answers) = if labels.is_empty() {
            let answer = input.answer.as_deref().unwrap_or_default().trim().to_owned();
            (answer.clone(), vec![answer])
        } else {
            (labels.join(&PLAN_CARD.answer_text.joiner), labels)
        };
        out.insert("answer".into(), Value::String(answer));
        out.insert("answers".into(), Value::from(answers));
        return Some(Value::Object(out));
    }
    let decision = input.decision.clone().unwrap_or_default();
    out.insert("fresh".into(), Value::Bool(decision == "approved" && input.fresh == Some(true)));
    out.insert("decision".into(), Value::String(decision));
    let feedback = input.feedback.as_deref().map(str::trim).filter(|f| !f.is_empty());
    out.insert("feedback".into(), feedback.map_or(Value::Null, |f| Value::String(f.to_owned())));
    if let Some(CardAnswers::ByQuestion(by_question)) = &input.answers {
        let picked: serde_json::Map<String, Value> = by_question
            .iter()
            .map(|(id, labels)| (id.clone(), trimmed_picks(labels)))
            .filter(|(_, labels)| !labels.is_empty())
            .map(|(id, labels)| (id, Value::from(labels)))
            .collect();
        out.insert("answers".into(), Value::Object(picked));
    }
    Some(Value::Object(out))
}

/// Why an answer cannot be sent (`None` = fine). A plan needs a decision;
/// approving needs every question answered; a single-choice question takes
/// one answer; without `custom` every answer must be an option's label. A
/// question card needs one answer (`answers`, else `answer`).
pub fn answer_issue(card: &Value, input: &CardAnswerInput) -> Option<AnswerIssue> {
    if str_field(card, "kind") == Some("plan") {
        let decision = input.decision.as_deref();
        if decision != Some("approved") && decision != Some("rejected") {
            return Some(AnswerIssue::Decision);
        }
        let empty = BTreeMap::new();
        let answers = match &input.answers {
            Some(CardAnswers::ByQuestion(map)) => map,
            _ => &empty,
        };
        // #EXP-2296: the pages' questions in page order.
        let questions = plan_questions(card);
        for id in answers.keys() {
            if !questions.iter().any(|question| question.id == *id) {
                return Some(AnswerIssue::Unknown);
            }
        }
        for question in &questions {
            let picked = trimmed_picks(answers.get(&question.id).map(Vec::as_slice).unwrap_or(&[]));
            if picked.is_empty() {
                if decision == Some("approved") {
                    return Some(AnswerIssue::Missing);
                }
                continue;
            }
            let labels: Vec<String> = question.options.iter().map(|option| option.label.clone()).collect();
            if let Some(issue) = option_issue(&labels, question.multi, question.custom, &picked) {
                return Some(issue);
            }
        }
        return None;
    }
    let picked = match &input.answers {
        Some(CardAnswers::Labels(labels)) => trimmed_picks(labels),
        _ => match input.answer.as_deref().map(str::trim) {
            Some(answer) if !answer.is_empty() => vec![answer.to_owned()],
            _ => Vec::new(),
        },
    };
    if picked.is_empty() {
        return Some(AnswerIssue::Missing);
    }
    let labels: Vec<String> = strings(array_field(card, "options"));
    let multi = card.get("multi").and_then(Value::as_bool) == Some(true);
    let custom = card.get("custom").and_then(Value::as_bool) != Some(false);
    option_issue(&labels, multi, custom, &picked)
}

fn option_issue(labels: &[String], multi: bool, custom: bool, picked: &[String]) -> Option<AnswerIssue> {
    if !multi && picked.len() > 1 {
        return Some(AnswerIssue::Multi);
    }
    if !custom && picked.iter().any(|label| !labels.iter().any(|option| option.trim() == label)) {
        return Some(AnswerIssue::Unknown);
    }
    None
}

/// The text the agent reads as its next message once the card is answered:
/// the decision line (a fresh approval carries the plan), the answers block
/// (answered questions only, card order), the surface's data model as
/// compact JSON with sorted keys, the feedback. Paragraphs joined by a blank
/// line.
pub fn answer_text(card: &Value) -> String {
    let t = &PLAN_CARD.answer_text;
    let mut parts: Vec<String> = Vec::new();
    let is_plan = str_field(card, "kind") == Some("plan");
    // #EXP-1561: a dismissed card answers only that it was dismissed.
    if is_dismissed(card) {
        return if is_plan {
            t.dismissed_plan.clone()
        } else {
            t.dismissed_question.replace("{question}", str_field(card, "question").unwrap_or_default())
        };
    }
    if is_plan {
        if str_field(card, "decision") == Some("approved") {
            if card.get("fresh").and_then(Value::as_bool) == Some(true) {
                parts.push(t.approved_fresh.replace("{plan}", &plan_markdown(card)));
            } else {
                parts.push(t.approved.clone());
            }
        } else {
            parts.push(t.rejected.clone());
        }
        let answers = card.get("answers").and_then(Value::as_object);
        let lines: Vec<String> = plan_questions(card)
            .iter()
            .filter_map(|question| {
                let picked = strings(answers?.get(&question.id)?.as_array()?);
                if picked.is_empty() {
                    return None;
                }
                Some(
                    t.answer_line
                        .replace("{prompt}", &question.prompt)
                        .replace("{answer}", &picked.join(&t.joiner)),
                )
            })
            .collect();
        if !lines.is_empty() {
            let mut block = vec![t.answers.clone()];
            block.extend(lines);
            parts.push(block.join("\n"));
        }
    } else {
        let answers = strings(array_field(card, "answers"));
        let picked =
            if !answers.is_empty() { answers.join(&t.joiner) } else { str_field(card, "answer").unwrap_or_default().to_owned() };
        parts.push(
            t.question.replace("{question}", str_field(card, "question").unwrap_or_default()).replace("{answer}", &picked),
        );
    }
    if let Some(data) = card.get("surfaceData").filter(|v| v.is_object() || v.is_array()) {
        parts.push(t.surface_data.replace("{json}", &stable_json(data)));
    }
    if is_plan {
        if let Some(feedback) = str_field(card, "feedback").map(str::trim).filter(|f| !f.is_empty()) {
            parts.push(t.feedback.replace("{feedback}", feedback));
        }
    }
    // #EXP-2740: the annotated pictures' marks, before the files they name.
    let annotations = crate::annotation::read_annotations(card.get("answerAnnotations"));
    let paragraph = crate::annotation::annotations_paragraph(&annotations, array_field(card, "answerAttachments"));
    if !paragraph.is_empty() {
        parts.push(paragraph);
    }
    // #EXP-2324: the answer's pictures and files, localized by the device.
    let block = answer_attachment_block(card);
    if !block.is_empty() {
        parts.push(block);
    }
    parts.join("\n\n")
}

/// #EXP-2324 (`plan-card.json` ANSWER ATTACHMENTS): the card's
/// `answerAttachments` as the steered message's attachment block: every
/// image (in order) as `attachmentImage`, then every file as
/// `attachmentFile` (`]` and `\\` backslash-escaped), one per line; empty
/// for none.
pub fn answer_attachment_block(card: &Value) -> String {
    let t = &PLAN_CARD.answer_text;
    let list = array_field(card, "answerAttachments");
    let id_of = |entry: &Value| str_field(entry, "id").filter(|id| !id.is_empty()).map(str::to_owned);
    let is_image = |entry: &Value| entry.get("image").and_then(Value::as_bool) == Some(true);
    let images = list.iter().filter(|e| is_image(e)).filter_map(|e| id_of(e)).map(|id| t.attachment_image.replace("{id}", &id));
    let files = list.iter().filter(|e| !is_image(e)).filter_map(|e| {
        let id = id_of(e)?;
        let name = crate::image_message::escape_file_name(str_field(e, "name").unwrap_or_default());
        Some(t.attachment_file.replace("{id}", &id).replace("{name}", &name))
    });
    images.chain(files).collect::<Vec<_>>().join("\n")
}

/// #EXP-1561: a person dismissed the card (`dismissed: true`, or a plan's
/// decision `dismissed`).
pub fn is_dismissed(card: &Value) -> bool {
    card.get("dismissed").and_then(Value::as_bool) == Some(true)
        || (str_field(card, "kind") == Some("plan") && str_field(card, "decision") == Some("dismissed"))
}

/// JSON with object keys sorted at every depth, compact (one byte sequence
/// ×4; integral floats print like JS, `2.0` → `2`).
pub fn stable_json(value: &Value) -> String {
    match value {
        Value::Array(items) => format!("[{}]", items.iter().map(stable_json).collect::<Vec<_>>().join(",")),
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
            let body = entries
                .into_iter()
                .map(|(key, inner)| format!("{}:{}", Value::String(key.clone()), stable_json(inner)))
                .collect::<Vec<_>>()
                .join(",");
            format!("{{{body}}}")
        }
        Value::Number(number) => match number.as_f64() {
            // JS `String(n)`: an integral float below 1e21 prints its digits
            // (`2.0` → `2`, `1e20` → `100000000000000000000`, `-0` → `0`) —
            // through the float's own text, never an `i64` (which saturates
            // past ~9.22e18).
            Some(f) if number.is_f64() && f.fract() == 0.0 && f.abs() < 1e21 => {
                if f == 0.0 {
                    "0".to_string()
                } else {
                    format!("{f}")
                }
            }
            _ => number.to_string(),
        },
        other => other.to_string(),
    }
}

/// A landed picture upload.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedUpload {
    pub label: String,
    pub attachment_id: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// The card once `upload.label`'s upload landed: its `pictures` entry filled
/// and, on a plan, every `](upload:<label>)` embed pointed at the
/// attachment. An unknown label changes nothing.
pub fn resolve_upload(card: &Value, upload: &ResolvedUpload) -> Value {
    let pictures = array_field(card, "pictures");
    if !pictures.iter().any(|picture| str_field(picture, "label") == Some(upload.label.as_str())) {
        return card.clone();
    }
    let mut next = card.clone();
    let filled: Vec<Value> = pictures
        .iter()
        .map(|picture| {
            if str_field(picture, "label") != Some(upload.label.as_str()) {
                return picture.clone();
            }
            let mut entry = picture.as_object().cloned().unwrap_or_else(Map::new);
            entry.insert("attachmentId".into(), Value::String(upload.attachment_id.clone()));
            entry.insert("width".into(), upload.width.map(Value::from).unwrap_or(Value::Null));
            entry.insert("height".into(), upload.height.map(Value::from).unwrap_or(Value::Null));
            Value::Object(entry)
        })
        .collect();
    if let Some(object) = next.as_object_mut() {
        object.insert("pictures".into(), Value::Array(filled));
        let from = format!("]({}{})", PLAN_CARD.upload_scheme, upload.label);
        let to = format!("](/api/attachments/{})", upload.attachment_id);
        let embed = |text: &Value| text.as_str().map(|text| Value::String(text.replace(&from, &to)));
        if object.get("kind").and_then(Value::as_str) == Some("plan") {
            // Every page's text (#EXP-2294); #EXP-2296: no stored `plan`.
            if let Some(Value::Array(pages)) = object.get_mut("pages") {
                for page in pages.iter_mut().filter_map(Value::as_object_mut) {
                    if let Some(text) = page.get("text").and_then(embed) {
                        page.insert("text".into(), text);
                    }
                }
            }
        } else if let Some(text) = object.get("text").and_then(embed) {
            object.insert("text".into(), text);
        }
    }
    next
}

/// The attachment a picture label resolved to (`None` = no label, no
/// pictures, unknown label or not uploaded yet). `pictures` = the card's
/// `pictures` value (an array, or null/absent).
pub fn picture_for(pictures: Option<&Value>, label: Option<&str>) -> Option<String> {
    let label = label?;
    pictures?
        .as_array()?
        .iter()
        .find(|picture| str_field(picture, "label") == Some(label))
        .and_then(|picture| str_field(picture, "attachmentId"))
        .map(str::to_owned)
}

/// How a question's options render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionRows {
    /// THE option rows (label + description, a check when picked).
    List,
    /// Picture tiles (`PLAN_CARD.tiles`).
    Tiles,
}

impl OptionRows {
    pub fn key(self) -> &'static str {
        match self {
            OptionRows::List => "list",
            OptionRows::Tiles => "tiles",
        }
    }
}

/// Text-only options = THE option list; any option with a picture = tiles.
/// Each item = an option's resolved attachment id (`None` = no picture),
/// e.g. `picture_for(card.get("pictures"), option.picture)`.
pub fn option_rows(attachment_ids: &[Option<String>]) -> OptionRows {
    if attachment_ids.iter().any(|id| id.as_deref().is_some_and(|id| !id.is_empty())) {
        OptionRows::Tiles
    } else {
        OptionRows::List
    }
}

// --- #EXP-2294: paged plans (plan-card.json `pages`) ----------------------

/// A page's question, normalized (`multi`/`custom` and every option field set).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanPageQuestion {
    pub id: String,
    pub prompt: String,
    pub multi: bool,
    pub custom: bool,
    pub options: Vec<PlanPageOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanPageOption {
    pub label: String,
    pub description: Option<String>,
    /// The picture's LABEL in the card's `pictures`.
    pub picture: Option<String>,
}

/// One page of a plan as `plan_pages` reads it (`pictures` = labels).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanPage {
    pub title: Option<String>,
    pub text: Option<String>,
    pub pictures: Vec<String>,
    /// #EXP-2374: the page's own genUI view (`{version, root, data?}`,
    /// painted under its text and pictures), `None` = none. Stored only
    /// when set; the card's `surface` is never folded in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<Value>,
    pub question: Option<PlanPageQuestion>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanPagesSpec {
    question_id: String,
}

#[derive(Deserialize)]
pub(crate) struct PlanPagesFixture {
    pages: PlanPagesSpec,
}

static PLAN_PAGES: LazyLock<PlanPagesSpec> =
    LazyLock::new(|| serde_json::from_str::<PlanPagesFixture>(PLAN_CARD_JSON).expect("plan-card.json pages").pages);

/// The question id a question card's one page carries (`pages.questionId`).
pub fn page_question_id() -> &'static str {
    &PLAN_PAGES.question_id
}

fn trimmed_or_none(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
}

fn non_empty(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned)
}

/// A question in the page form; one without a string id/prompt = `None`.
pub fn page_question(raw: &Value) -> Option<PlanPageQuestion> {
    let id = str_field(raw, "id")?;
    let prompt = str_field(raw, "prompt")?;
    Some(PlanPageQuestion {
        id: id.to_owned(),
        prompt: prompt.to_owned(),
        multi: raw.get("multi").and_then(Value::as_bool) == Some(true),
        custom: raw.get("custom").and_then(Value::as_bool) != Some(false),
        options: array_field(raw, "options")
            .iter()
            .filter_map(|option| {
                Some(PlanPageOption {
                    label: str_field(option, "label")?.to_owned(),
                    description: non_empty(option.get("description")),
                    picture: non_empty(option.get("picture")),
                })
            })
            .collect(),
    })
}

fn is_fence(line: &str) -> bool {
    let rest = line.trim_start_matches(' ');
    line.len() - rest.len() <= 3 && (rest.starts_with("```") || rest.starts_with("~~~"))
}

/// The card as pages: stored `pages`; a question card = one page.
/// #EXP-2296 SEALED FALLBACK (permanent): a plan without pages (a SEALED
/// card from before #EXP-2294, whose ciphertext holds only the markdown
/// `plan` + `questions`; the server cannot rewrite it) = its `plan` split at
/// its `## ` headings, then one page per question. This is the ONLY reader
/// of a card's `plan` / `questions` on the desktop.
/// #EXP-2374: a declared picture no page shows ([`placed_labels`]) joins
/// the FIRST page's pictures, so it never vanishes.
pub fn plan_pages(card: &Value) -> Vec<PlanPage> {
    let mut pages = read_pages(card);
    let placed = placed_labels(card, &pages);
    let mut unplaced: Vec<String> = Vec::new();
    for picture in array_field(card, "pictures") {
        if let Some(label) = str_field(picture, "label") {
            if !placed.contains(label) && !unplaced.iter().any(|seen| seen == label) {
                unplaced.push(label.to_owned());
            }
        }
    }
    if unplaced.is_empty() {
        return pages;
    }
    match pages.first_mut() {
        Some(first) => first.pictures.extend(unplaced),
        None => pages.push(PlanPage { title: None, text: None, pictures: unplaced, surface: None, question: None }),
    }
    pages
}

/// #EXP-2374: the labels some page already shows: a page picture, an option
/// picture, or an embed in a page's text (`upload:<label>` or, once
/// uploaded, `/api/attachments/<its id>`).
fn placed_labels(card: &Value, pages: &[PlanPage]) -> std::collections::HashSet<String> {
    let mut placed = std::collections::HashSet::new();
    let texts = pages.iter().map(|page| page.text.as_deref().unwrap_or_default()).collect::<Vec<_>>().join("\n");
    for page in pages {
        placed.extend(page.pictures.iter().cloned());
        for option in page.question.iter().flat_map(|question| &question.options) {
            if let Some(picture) = &option.picture {
                placed.insert(picture.clone());
            }
        }
    }
    for picture in array_field(card, "pictures") {
        let Some(label) = str_field(picture, "label") else { continue };
        if texts.contains(&format!("]({}{label})", PLAN_CARD.upload_scheme)) {
            placed.insert(label.to_owned());
        }
        if let Some(id) = str_field(picture, "attachmentId") {
            if texts.contains(&format!("](/api/attachments/{id})")) {
                placed.insert(label.to_owned());
            }
        }
    }
    placed
}

/// A stored page's `surface`: an object with `root`, else `None`.
fn page_surface(raw: Option<&Value>) -> Option<Value> {
    raw.filter(|surface| surface.as_object().is_some_and(|object| object.contains_key("root"))).cloned()
}

fn read_pages(card: &Value) -> Vec<PlanPage> {
    if str_field(card, "kind") == Some("question") {
        let descriptions = array_field(card, "optionDescriptions");
        let pictures = array_field(card, "optionPictures");
        let options = array_field(card, "options")
            .iter()
            .enumerate()
            .filter_map(|(index, label)| {
                Some(PlanPageOption {
                    label: label.as_str()?.to_owned(),
                    description: non_empty(descriptions.get(index)),
                    picture: non_empty(pictures.get(index)),
                })
            })
            .collect();
        let question = PlanPageQuestion {
            id: page_question_id().to_owned(),
            prompt: str_field(card, "question").unwrap_or_default().to_owned(),
            multi: card.get("multi").and_then(Value::as_bool) == Some(true),
            custom: card.get("custom").and_then(Value::as_bool) != Some(false),
            options,
        };
        return vec![PlanPage {
            title: None,
            text: trimmed_or_none(card.get("text")),
            pictures: strings(array_field(card, "textPictures")),
            surface: None,
            question: Some(question),
        }];
    }
    let stored = array_field(card, "pages");
    if !stored.is_empty() {
        return stored
            .iter()
            .filter(|raw| raw.is_object())
            .map(|raw| PlanPage {
                title: trimmed_or_none(raw.get("title")),
                text: trimmed_or_none(raw.get("text")),
                pictures: strings(array_field(raw, "pictures")),
                surface: page_surface(raw.get("surface")),
                question: raw.get("question").and_then(page_question),
            })
            .filter(|page| {
                page.title.is_some() || page.text.is_some() || !page.pictures.is_empty() || page.surface.is_some() || page.question.is_some()
            })
            .collect();
    }
    // #EXP-2296 SEALED FALLBACK (permanent): see `plan_pages`.
    let mut pages = Vec::new();
    let mut title: Option<String> = None;
    let mut lines: Vec<&str> = Vec::new();
    let mut headed = false;
    let mut fenced = false;
    let flush = |pages: &mut Vec<PlanPage>, title: &Option<String>, lines: &[&str], headed: bool| {
        let text = Some(lines.join("\n").trim().to_owned()).filter(|text| !text.is_empty());
        if headed || text.is_some() {
            pages.push(PlanPage { title: title.clone(), text, pictures: Vec::new(), surface: None, question: None });
        }
    };
    for line in str_field(card, "plan").unwrap_or_default().split('\n') {
        if is_fence(line) {
            fenced = !fenced;
        }
        if !fenced && line.starts_with("## ") {
            flush(&mut pages, &title, &lines, headed);
            title = Some(line[3..].trim().to_owned()).filter(|title| !title.is_empty());
            lines.clear();
            headed = true;
            continue;
        }
        lines.push(line);
    }
    flush(&mut pages, &title, &lines, headed);
    for raw in array_field(card, "questions") {
        if let Some(question) = page_question(raw) {
            pages.push(PlanPage { title: None, text: None, pictures: Vec::new(), surface: None, question: Some(question) });
        }
    }
    pages
}

/// #EXP-2296: the questions of a plan in page order (a question card's: its
/// one question as a page question). What answers are keyed by.
pub fn plan_questions(card: &Value) -> Vec<PlanPageQuestion> {
    plan_pages(card).into_iter().filter_map(|page| page.question).collect()
}

/// #EXP-2296: a plan's one-line-preview source (`planPreviewText`): a
/// DIGEST card's cut `plan` (no pages ride a digest), else
/// [`plan_markdown`].
pub fn plan_preview_text(card: &Value) -> String {
    if let Some(plan) = str_field(card, "plan") {
        if !card.get("pages").is_some_and(Value::is_array) {
            return plan.to_owned();
        }
    }
    let mut paged = card.clone();
    if let Some(object) = paged.as_object_mut() {
        object.insert("kind".into(), Value::String("plan".into()));
    }
    plan_markdown(&paged)
}

/// #EXP-2296: the plan as ONE markdown text (`planMarkdownCases`): what a
/// fresh approval carries ([`answer_text`]) and every one-line preview
/// reads. Each page of [`plan_pages`] gives its blocks `## {title}`, the
/// text and one picture embed per picture (`![{label}](/api/attachments/{id})`
/// once uploaded, else `![{label}](upload:{label})`); blocks and pages join
/// by a blank line (a question-only page adds nothing); nothing at all = the
/// card's title, else "". A question card = "".
pub fn plan_markdown(card: &Value) -> String {
    if str_field(card, "kind") != Some("plan") {
        return String::new();
    }
    let pictures = card.get("pictures");
    let texts: Vec<String> = plan_pages(card)
        .iter()
        .filter_map(|page| {
            let mut blocks: Vec<String> = Vec::new();
            if let Some(title) = &page.title {
                blocks.push(format!("## {title}"));
            }
            if let Some(text) = &page.text {
                blocks.push(text.clone());
            }
            for label in &page.pictures {
                blocks.push(match picture_for(pictures, Some(label)) {
                    Some(id) => format!("![{label}](/api/attachments/{id})"),
                    None => format!("![{label}]({}{label})", PLAN_CARD.upload_scheme),
                });
            }
            (!blocks.is_empty()).then(|| blocks.join("\n\n"))
        })
        .collect();
    let plan = texts.join("\n\n");
    if plan.is_empty() {
        return str_field(card, "title").map(str::trim).unwrap_or_default().to_owned();
    }
    plan
}

/// #EXP-2331 (plan-card.json `designSystem`): the design system version a
/// card's surfaces paint with, stamped by the server when it was posted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardDesignSystem {
    pub id: String,
    pub name: Option<String>,
    pub version: i64,
}

/// #EXP-2331 (`designSystem.cases`): the card's pin, `None` = the default theme.
pub fn card_design_system(card: &Value) -> Option<CardDesignSystem> {
    let pin = card.get("designSystem")?.as_object()?;
    let id = pin.get("id")?.as_str().filter(|id| !id.is_empty())?;
    let version = pin.get("version")?;
    // An integer >= 1 (1.0 reads as 1 like JSON numbers elsewhere; 1.5 does not).
    let version = version.as_i64().or_else(|| version.as_f64().filter(|v| v.fract() == 0.0).map(|v| v as i64)).filter(|v| *v >= 1)?;
    let name = pin.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).map(str::to_string);
    Some(CardDesignSystem { id: id.to_string(), name, version })
}

/// #EXP-2331 (`designSystem.specimen`): the pinned specimen's pin, its
/// version's document and the page view it shows.
pub fn design_system_specimen() -> (CardDesignSystem, Value, Value) {
    let fixture: Value = serde_json::from_str(PLAN_CARD_JSON).expect("plan-card.json");
    let specimen = &fixture["designSystem"]["specimen"];
    let pin = serde_json::from_value(specimen["pin"].clone()).expect("designSystem.specimen.pin");
    (pin, specimen["document"].clone(), specimen["pageSurface"].clone())
}

/// #EXP-2331 (`designSystem.captionCases`): the caption above a card's surface.
pub fn surface_caption(pin: Option<&CardDesignSystem>) -> String {
    let copy = &PLAN_CARD.copy;
    match pin.and_then(|pin| pin.name.as_deref().map(|name| (name, pin.version))) {
        Some((name, version)) => copy.surface_with.replace("{name}", name).replace("{version}", &version.to_string()),
        None => copy.surface.clone(),
    }
}

#[cfg(test)]
mod tests {

    /// #EXP-2331: `designSystem.cases` + `captionCases`.
    #[test]
    fn design_system_cases() {
        for case in cases_in("designSystem", "cases") {
            let expected: Option<CardDesignSystem> = serde_json::from_value(case["expected"].clone()).unwrap();
            assert_eq!(card_design_system(&case["card"]), expected, "{}", case["name"]);
        }
        for case in cases_in("designSystem", "captionCases") {
            let pin: Option<CardDesignSystem> = serde_json::from_value(case["pin"].clone()).unwrap();
            assert_eq!(surface_caption(pin.as_ref()), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    fn cases_in(section: &str, name: &str) -> Vec<Value> {
        fixture()[section][name].as_array().cloned().unwrap()
    }

    /// #EXP-2900: an answer keeps its own caps (four pictures, four files),
    /// not the composer's shared message cap.
    #[test]
    fn an_answer_keeps_its_own_attachment_caps() {
        use crate::composer_attachments::AttachmentCaps;
        assert_eq!(answer_attachment_caps(), AttachmentCaps::Split { images: 4, files: 4 });
    }

    /// EXP-1458: the writer's answered card = the server's `answeredCard`.
    #[test]
    fn answered_cards_match_the_server_shape() {
        let question = serde_json::json!({"kind": "question", "question": "Which?", "options": ["A", "B"], "multi": true});
        let input = CardAnswerInput {
            answer: Some("A, B".into()),
            answers: Some(CardAnswers::Labels(vec![" A ".into(), "B".into(), " ".into()])),
            ..Default::default()
        };
        let answered = answered_card(&question, &input).unwrap();
        assert_eq!(answered["answers"], serde_json::json!(["A", "B"]));
        assert_eq!(answered["answer"], serde_json::json!(["A", "B"].join(&PLAN_CARD.answer_text.joiner)));
        let free = CardAnswerInput { answer: Some("  my words ".into()), ..Default::default() };
        let answered = answered_card(&question, &free).unwrap();
        assert_eq!((answered["answer"].as_str(), answered["answers"].clone()), (Some("my words"), serde_json::json!(["my words"])));

        let plan = serde_json::json!({"kind": "plan", "pages": [{"title": null, "text": "Do it", "pictures": [], "question": null}]});
        let mut picks = BTreeMap::new();
        picks.insert("q1".to_string(), vec!["Yes".to_string()]);
        picks.insert("q2".to_string(), vec![" ".to_string()]);
        let input = CardAnswerInput {
            decision: Some("approved".into()),
            fresh: Some(true),
            feedback: Some("  ".into()),
            answers: Some(CardAnswers::ByQuestion(picks)),
            ..Default::default()
        };
        let answered = answered_card(&plan, &input).unwrap();
        assert_eq!(
            answered,
            serde_json::json!({"kind": "plan", "pages": [{"title": null, "text": "Do it", "pictures": [], "question": null}], "decision": "approved", "fresh": true, "feedback": null, "answers": {"q1": ["Yes"]}})
        );
        assert!(answered_card(&serde_json::json!({"kind": "report"}), &input).is_none());
    }
    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(&crate::whole_fixture("plan-card.json")).unwrap()
    }

    fn cases(name: &str) -> Vec<Value> {
        let cases = fixture()[name].as_array().cloned().unwrap();
        assert!(!cases.is_empty(), "{name} empty");
        cases
    }

    #[test]
    fn spec_parses() {
        assert_eq!(PLAN_CARD.upload_scheme, "upload:");
        assert_eq!(copy().answer_issues.missing, "Answer every question to approve");
        assert_eq!(tiles().columns, 2);
        assert_eq!(test_ids().card, "plan-card");
    }

    /// NEW-6: the stepper's threshold, its step line and its test ids.
    #[test]
    fn the_stepper_parses() {
        assert!(!stepper().steps(1));
        assert!(stepper().steps(stepper().min_questions));
        assert_eq!(copy().step_label(2, 3), "Question 2 of 3");
        assert_eq!(test_ids().decision, "plan-card-decision");
        assert!(stepper().button_gap > 0.0);
    }

    #[test]
    fn spec_carries_the_look_and_captions() {
        let c = copy();
        for s in [&c.answered, &c.answering, &c.specimen.pending, &c.specimen.answered, &c.specimen.approved] {
            assert!(!s.is_empty());
        }
        assert_eq!(c.feedback_line("Ship it"), "Feedback: Ship it");
        let t = tiles();
        for v in [t.picture_radius, t.stroke, t.placeholder_glyph, t.label_gap, t.inert_opacity] {
            assert!(v > 0.0);
        }
        let k = card();
        for v in [
            k.picture_radius,
            k.picture_stroke,
            k.surface_radius,
            k.surface_padding,
            k.surface_label_gap,
            k.block_gap,
            k.block_inner_gap,
            k.options_gap,
            k.row_min_height,
            k.row_radius,
            k.field_min_height,
            k.inert_opacity,
            k.list_indent,
            k.heading_scale,
        ] {
            assert!(v > 0.0);
        }
        assert!(k.inert_opacity < 1.0 && k.heading_scale > 1.0);
    }

    #[test]
    fn answer_text_cases() {
        for case in cases("answerTextCases") {
            assert_eq!(answer_text(&case["card"]), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn answer_issue_cases() {
        for case in cases("answerIssueCases") {
            let got = answer_issue(&case["card"], &CardAnswerInput::from_json(&case["input"])).map(AnswerIssue::key);
            assert_eq!(got, case["expected"].as_str(), "{}", case["name"]);
        }
    }

    #[test]
    fn issue_copy_resolves() {
        assert_eq!(AnswerIssue::Decision.copy(), "Pick a decision");
        assert_eq!(AnswerIssue::Multi.copy(), "This question takes one answer");
    }

    #[test]
    fn resolve_upload_cases() {
        for case in cases("resolveUploadCases") {
            let upload = &case["upload"];
            let resolved = resolve_upload(
                &case["card"],
                &ResolvedUpload {
                    label: upload["label"].as_str().unwrap().into(),
                    attachment_id: upload["attachmentId"].as_str().unwrap().into(),
                    width: upload["width"].as_u64().map(|w| w as u32),
                    height: upload["height"].as_u64().map(|h| h as u32),
                },
            );
            assert_eq!(resolved, case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn plan_pages_cases() {
        for case in cases("planPagesCases") {
            let expected: Vec<PlanPage> = serde_json::from_value(case["expected"].clone()).unwrap();
            assert_eq!(plan_pages(&case["card"]), expected, "{}", case["name"]);
        }
    }

    #[test]
    fn plan_markdown_cases() {
        for case in cases("planMarkdownCases") {
            assert_eq!(plan_markdown(&case["card"]), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    /// `planMarkdown` round-trips through the sealed fallback for text pages.
    #[test]
    fn plan_markdown_round_trips_through_the_sealed_fallback() {
        let pages = cases("planPagesCases")[1]["expected"].clone();
        let plan = plan_markdown(&serde_json::json!({"kind": "plan", "pages": pages}));
        let expected: Vec<PlanPage> = serde_json::from_value(pages).unwrap();
        assert_eq!(plan_pages(&serde_json::json!({"kind": "plan", "plan": plan})), expected);
    }

    #[test]
    fn picture_for_cases() {
        for case in cases("pictureForCases") {
            let pictures = Some(&case["pictures"]).filter(|v| !v.is_null());
            let got = picture_for(pictures, case["label"].as_str());
            assert_eq!(got.as_deref(), case["expected"].as_str(), "{}", case["name"]);
        }
    }

    #[test]
    fn surface_readable_cases() {
        for case in cases("surfaceReadableCases") {
            let surface = crate::session_tree::card_surface(Some(&case["surface"]));
            assert_eq!(surface.map(|s| s.readable()), case["expected"].as_bool(), "{}", case["name"]);
        }
    }

    #[test]
    fn option_rows_cases() {
        for case in cases("optionRowsCases") {
            let ids: Vec<Option<String>> = case["options"]
                .as_array()
                .unwrap()
                .iter()
                .map(|option| option["attachmentId"].as_str().map(str::to_owned))
                .collect();
            assert_eq!(option_rows(&ids).key(), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn stable_json_sorts_every_depth() {
        let value: Value = serde_json::from_str(r#"{"b":[{"z":1,"a":2.0}],"a":"x\"y","c":null}"#).unwrap();
        assert_eq!(stable_json(&value), r#"{"a":"x\"y","b":[{"a":2,"z":1}],"c":null}"#);
    }

    /// An integral float prints like JS `String(n)` up to 1e21 — including
    /// the whole numbers past `i64::MAX` (~9.22e18) that a cast saturated.
    #[test]
    fn stable_json_prints_integral_floats_like_js() {
        let value: Value = serde_json::from_str("[2.0, -3.0, 9300000000000000000.0, 1e20, -1e20, -0.0, 1.5, 7]").unwrap();
        assert_eq!(stable_json(&value), "[2,-3,9300000000000000000,100000000000000000000,-100000000000000000000,0,1.5,7]");
    }
}
