//! #EDE-362: NEEDS YOU (needs-you.json, the app's page,
//! [`crate::needs_you`]) as eDE's shell draws it: the page `needs-you` of
//! [`crate::ede_docs`]. The app draws THE decision card (decision-card.json)
//! in gpui, so the holder builds it from the catalogue over the same rows
//! ([`crate::needs_you::rows_in_all_teams`]), models
//! ([`crate::decision_card::model_of`], `domain::decision_card`) and answer
//! path (`sessions.answer` through [`crate::session_chat::answer_card`],
//! sealed like the app's own buttons), so every card answers IN PLACE:
//!
//! - the installs waiting for this install's approval sit on top
//!   ([`crate::install_approval::pending_tree`], the app's own genUI band):
//!   Approve / Remove go the shell's own press path (the install and the
//!   code compared, `session_holder::run_command`); this install
//!   waiting shows its code ([`crate::install_approval::waiting_tree`]);
//! - a card: its caption (`Plan · <chat>`) and age, the step counter, the
//!   open-chat button (the shell's chat window on the asking root), the
//!   headline, the current step (a page's title, text and question; a
//!   plan's Review with the answers and Notes) and the footer (Back, then
//!   Dismiss / Request changes, Next / Approve / Answer, as
//!   `decision_footer` says);
//! - a question's options: Radio (one pick) or a Checkbox each (several),
//!   the free text a Textarea.
//!
//! The picks, texts, notes and step are the page's draft per card (the
//! app's `plan_card` draft is a window's, so the shell keeps its own here).
//! Typing stays in the shell's view (the Textareas bind `/text/<card>/<slot>`):
//! each edit reaches the holder as an input event, and the document carries
//! the drafts' texts as `data.text` with a `seeds.text` seq the shell takes
//! only when it moves (the page starts, a card's draft goes), so the fields
//! show what an answer sends and an echo never writes over what is typed.
//! A card with a genUI form (`surface`) is answered in its chat: here it
//! shows only Open chat. Not yet the shell's: the answer's pictures and
//! drawings (the app's strip).
//!
//! Events: `open {key}` (go `chat:<root>`), `pick {card, slot, multi}`,
//! `step {card, to}`, `primary {card}`, `secondary {card}`, `approve` /
//! `remove {id}` (an install), inputs on `/text/<card>/<slot>`.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

use api::bus::DocEvent;
use domain::decision_card::{
    decision_counter, decision_footer, decision_headline, decision_steps, review_rows, DecisionKind, DecisionPrimary, DecisionSecondary, DecisionStepKind, DECISION_CARD,
};
use domain::needs_you::{NeedsYouRow, NEEDS_YOU};
use domain::session_tree::{PlanQuestion, QuestionOption, SessionChatRow};
use gpui::{App, AppContext as _, Context, Entity, Subscription};
use serde_json::{json, Value};
use sync::Store;

use crate::decision_card::DecisionModel;
use crate::plan_card as card;

/// The page's key.
pub(crate) const PAGE: &str = "needs-you";

/// The document's surface id.
const SURFACE_ID: &str = "ede-needs-you";

/// The slot of a plan's notes (Review).
const NOTES: &str = "notes";

/// A card's draft: the step, the picks and texts per slot (a plan's
/// question ids, a question card's [`card::QUESTION_KEY`]), the notes.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Draft {
    pub step: usize,
    pub picks: BTreeMap<String, Vec<String>>,
    pub text: BTreeMap<String, String>,
}

impl Draft {
    fn answer(&self, slot: &str, multi: bool) -> Vec<String> {
        card::question_answer(self.picks.get(slot).map(Vec::as_slice).unwrap_or_default(), self.text.get(slot).map(String::as_str).unwrap_or_default(), multi)
    }

    fn plan_answers(&self, questions: &[PlanQuestion]) -> BTreeMap<String, Vec<String>> {
        questions
            .iter()
            .filter_map(|question| {
                let answer = self.answer(&question.id, question.multi);
                (!answer.is_empty()).then(|| (question.id.clone(), answer))
            })
            .collect()
    }

    fn notes(&self) -> String {
        self.text.get(NOTES).map(|notes| notes.trim().to_string()).unwrap_or_default()
    }
}

/// One card as the page draws it.
pub(crate) struct Entry {
    pub row: NeedsYouRow,
    /// The whole card (`None`: not synced here: the row alone, Open).
    pub card: Option<SessionChatRow>,
    pub model: Option<DecisionModel>,
    pub draft: Draft,
    /// Its answer is on the way (no second press).
    pub answering: bool,
}

/// What the page draws.
#[derive(Default)]
pub(crate) struct NeedsYouInput {
    pub ready: bool,
    pub entries: Vec<Entry>,
    /// The installs band, or this install waiting (`install_approval`'s trees).
    pub installs: Option<Value>,
}

fn text(id: String, text: &str, variant: &str) -> Value {
    json!({"id": id, "component": "Text", "props": {"text": text, "variant": variant}})
}

fn action(name: &str, context: Value) -> Value {
    json!({"event": {"name": name, "context": context}})
}

/// A question: its prompt (a plan page's), the options, the free text.
fn question_block(mid: &str, slot: &str, slot_index: &str, prompt: Option<&str>, options: &[QuestionOption], multi: bool, custom: bool, draft: &Draft, enabled: bool) -> Value {
    let id = format!("ny-{mid}-q{slot_index}");
    let mut children: Vec<Value> = Vec::new();
    if let Some(prompt) = prompt.filter(|p| !p.trim().is_empty()) {
        children.push(text(format!("{id}-prompt"), prompt, "label"));
    }
    let picked: &[String] = draft.picks.get(slot).map(Vec::as_slice).unwrap_or_default();
    let context = json!({"card": mid, "slot": slot, "multi": multi});
    if !options.is_empty() && multi {
        children.push(text(format!("{id}-choose"), &domain::plan_card::copy().choose_any, "caption"));
        for (i, option) in options.iter().enumerate() {
            let mut context = context.clone();
            context["label"] = json!(option.label);
            children.push(json!({
                "id": format!("{id}-o{i}"), "component": "Checkbox",
                "props": {"label": option.label, "name": format!("{id}-o{i}"), "checked": picked.contains(&option.label), "disabled": !enabled},
                "on": {"change": action("pick", context)},
            }));
        }
    } else if !options.is_empty() {
        let items: Vec<Value> = options.iter().map(|o| json!({"label": o.label, "value": o.label, "description": o.description})).collect();
        let mut radio = json!({
            "id": format!("{id}-options"), "component": "Radio",
            "props": {"name": format!("{id}-options"), "options": items, "value": picked.first().cloned().unwrap_or_default()},
        });
        if enabled {
            radio["on"] = json!({"change": action("pick", context)});
        }
        children.push(radio);
    }
    if custom {
        let placeholder = if options.is_empty() { DECISION_CARD.copy.answer.clone() } else { domain::plan_card::copy().custom.clone() };
        children.push(json!({
            "id": format!("{id}-text"), "component": "Textarea",
            "props": {"label": placeholder, "name": format!("{id}-text"), "placeholder": placeholder, "rows": 2, "autosize": true, "maxRows": 8, "variant": "row", "disabled": !enabled, "value": {"@path": format!("/text/{mid}/{slot_index}")}},
        }));
    }
    json!({"id": id, "component": "Stack", "props": {"direction": "vertical", "gap": "sm"}, "children": children})
}

/// The slot a question's text binds (`q` = the question card's; a plan
/// question's index).
fn slot_index(questions: &[PlanQuestion], slot: &str) -> String {
    if slot == card::QUESTION_KEY {
        return "q".into();
    }
    questions.iter().position(|q| q.id == slot).map(|i| i.to_string()).unwrap_or_else(|| "x".into())
}

/// A plan's Review: each question's answer (a press goes to its page), the notes.
fn review_block(mid: &str, model: &DecisionModel, draft: &Draft, enabled: bool) -> Value {
    let answers = draft.plan_answers(&model.questions);
    let mut rows: Vec<Value> = review_rows(&model.pages, &answers)
        .into_iter()
        .map(|row| {
            let icon = if row.answer.is_some() { &DECISION_CARD.icons.answered } else { &DECISION_CARD.icons.unanswered };
            json!({
                "id": format!("{}-{mid}-{}", DECISION_CARD.test_ids.review_row, row.step), "component": "Row",
                "props": {"title": row.prompt, "value": row.answer.clone().unwrap_or_default(), "placeholder": DECISION_CARD.copy.not_answered, "icon": icon, "pressable": enabled, "density": "compact"},
                "on": {"press": action("step", json!({"card": mid, "to": row.step}))},
            })
        })
        .collect();
    rows.push(json!({
        "id": format!("{}-{mid}", DECISION_CARD.test_ids.notes), "component": "Textarea",
        "props": {"label": DECISION_CARD.copy.notes, "name": format!("ny-{mid}-notes"), "placeholder": DECISION_CARD.copy.notes_placeholder, "rows": 2, "autosize": true, "maxRows": 8, "disabled": !enabled, "value": {"@path": format!("/text/{mid}/{NOTES}")}},
    }));
    json!({"id": format!("ny-{mid}-review"), "component": "Stack", "props": {"direction": "vertical", "gap": "sm"}, "children": rows})
}

/// #EDE-362: a card with a genUI form (its own `surface`, or a page's) is
/// answered in its chat, where the form draws: here it shows only Open chat.
fn has_form(card: &SessionChatRow, model: Option<&DecisionModel>) -> bool {
    let own = match card {
        SessionChatRow::Plan { surface, .. } | SessionChatRow::Question { surface, .. } => surface.is_some(),
        _ => false,
    };
    own || model.is_some_and(|m| m.pages.iter().any(|page| page.surface.is_some()))
}

/// Whether the primary may go now (`approveIssue` / `questionIssue`).
fn primary_ready(entry: &Entry, primary: DecisionPrimary) -> bool {
    let (Some(card_row), Some(model)) = (&entry.card, &entry.model) else { return false };
    match (primary, card_row) {
        (DecisionPrimary::Next, _) => true,
        (DecisionPrimary::Approve, _) => card::approve_issue(&model.questions, &entry.draft.plan_answers(&model.questions)).is_none(),
        (DecisionPrimary::Answer, SessionChatRow::Question { options, multi, custom, .. }) => {
            card::question_issue(options, *multi, *custom, &entry.draft.answer(card::QUESTION_KEY, *multi)).is_none()
        }
        _ => false,
    }
}

fn primary_label(primary: DecisionPrimary) -> &'static str {
    match primary {
        DecisionPrimary::Next => &DECISION_CARD.copy.next,
        DecisionPrimary::Approve => &DECISION_CARD.copy.approve,
        DecisionPrimary::Answer => &DECISION_CARD.copy.answer,
    }
}

/// THE decision card, in place.
fn card_node(entry: &Entry) -> Value {
    let row = &entry.row;
    let mid = row.message_id.as_str();
    let ids = &DECISION_CARD.test_ids;
    let layout = &DECISION_CARD.layout;
    let kind = entry.model.as_ref().map_or(if row.kind == domain::needs_you::NeedsYouKind::Plan { DecisionKind::Plan } else { DecisionKind::Question }, |m| m.kind);
    let steps = entry.model.as_ref().map(|m| decision_steps(m.kind, &m.pages)).unwrap_or_default();
    let step = entry.draft.step.min(steps.len().saturating_sub(1));
    let enabled = !entry.answering && entry.card.is_some();
    let copy = &DECISION_CARD.copy;

    // ── the caption row: `Plan · <chat>`, its age, the counter, open chat ──
    let mut caption = if kind == DecisionKind::Plan { copy.plan.clone() } else { copy.question.clone() };
    if !row.chat.trim().is_empty() {
        caption.push_str(&copy.separator);
        caption.push_str(&row.chat);
    }
    let mut head = vec![
        json!({"id": format!("ny-{mid}-dot"), "component": "Box", "style": {"width": layout.status_dot, "height": layout.status_dot, "borderRadius": "$radius.full", "backgroundColor": "$color.warning", "flexShrink": 0}}),
        json!({"id": format!("ny-{mid}-caption"), "component": "Text", "props": {"text": caption, "variant": "caption", "truncate": "end"}, "style": {"flexShrink": 1, "minWidth": 0}}),
        json!({"id": format!("ny-{mid}-age"), "component": "Text", "props": {"text": row.age, "variant": "caption"}, "style": {"flexShrink": 0}}),
        json!({"id": format!("ny-{mid}-fill"), "component": "Box", "style": {"flexGrow": 1}}),
    ];
    if let Some(counter) = decision_counter(step as i64, steps.len()) {
        head.push(json!({"id": format!("{}-{mid}", ids.counter), "component": "Text", "props": {"text": counter, "variant": "caption"}, "style": {"flexShrink": 0}}));
    }
    head.push(json!({
        "id": format!("{}-{mid}", ids.open_chat), "component": "Tooltip", "props": {"content": copy.open_chat},
        "children": [{"id": format!("{}-{mid}-button", ids.open_chat), "component": "Button", "props": {"icon": DECISION_CARD.icons.open_chat, "variant": "ghost", "size": "icon-xs"}, "on": {"press": action("open", json!({"key": format!("chat:{}", row.root_id)}))}}],
    }));
    let mut children = vec![json!({"id": format!("ny-{mid}-head"), "component": "Stack", "props": {"direction": "horizontal", "align": "center", "gap": "xs"}, "children": head})];

    // ── the headline ──
    let title = entry.model.as_ref().map_or(row.title.as_str(), |m| m.title.as_str());
    let headline = decision_headline(kind, title, false);
    children.push(if headline.markdown {
        json!({"id": format!("ny-{mid}-headline"), "component": "Markdown", "props": {"text": headline.text}})
    } else {
        json!({"id": format!("ny-{mid}-headline"), "component": "Text", "props": {"text": headline.text, "variant": "label"}})
    });

    let in_place = entry.card.as_ref().is_some_and(|card_row| !has_form(card_row, entry.model.as_ref()));

    // ── the current step ──
    if let (Some(card_row), Some(model), true) = (&entry.card, &entry.model, in_place) {
        match steps.get(step).map(|s| s.kind) {
            Some(DecisionStepKind::Review) => children.push(review_block(mid, model, &entry.draft, enabled)),
            Some(DecisionStepKind::Page) => {
                let page = &model.pages[step];
                if let Some(page_title) = page.title.as_deref().filter(|t| t.trim() != title.trim() && !t.trim().is_empty()) {
                    children.push(text(format!("ny-{mid}-page-title"), page_title, "label"));
                }
                if let Some(page_text) = page.text.as_deref().filter(|t| !t.trim().is_empty()) {
                    children.push(json!({"id": format!("ny-{mid}-page-{step}"), "component": "Markdown", "props": {"text": card::strip_pending_uploads(page_text)}, "style": {"opacity": 0.8}}));
                }
                match card_row {
                    SessionChatRow::Plan { .. } => {
                        if let Some(question) = crate::decision_card::page_question(&model.questions, page) {
                            let index = slot_index(&model.questions, &question.id);
                            children.push(question_block(mid, &question.id, &index, Some(&question.prompt), &question.options, question.multi, question.custom, &entry.draft, enabled));
                        }
                    }
                    SessionChatRow::Question { options, multi, custom, .. } => {
                        children.push(question_block(mid, card::QUESTION_KEY, "q", None, options, *multi, *custom, &entry.draft, enabled));
                    }
                    _ => {}
                }
            }
            None => {}
        }
    }

    // ── the footer ──
    if in_place && !steps.is_empty() {
        let footer = decision_footer(kind, step as i64, steps.len(), true);
        let mut buttons: Vec<Value> = Vec::new();
        if footer.back {
            buttons.push(json!({"id": format!("{}-{mid}", ids.back), "component": "Button", "props": {"label": copy.back, "variant": "ghost", "size": "sm", "disabled": !enabled}, "on": {"press": action("step", json!({"card": mid, "to": step - 1}))}}));
        }
        buttons.push(json!({"id": format!("ny-{mid}-footer-fill"), "component": "Box", "style": {"flexGrow": 1}}));
        if let Some(secondary) = footer.secondary {
            let (id, label) = match secondary {
                DecisionSecondary::RequestChanges => (&ids.request_changes, &copy.request_changes),
                DecisionSecondary::Dismiss => (&ids.dismiss, &copy.dismiss),
            };
            buttons.push(json!({"id": format!("{id}-{mid}"), "component": "Button", "props": {"label": label, "variant": "outline", "size": "sm", "disabled": !enabled}, "on": {"press": action("secondary", json!({"card": mid, "what": format!("{secondary:?}")}))}}));
        }
        let id = match footer.primary {
            DecisionPrimary::Next => &ids.next,
            DecisionPrimary::Approve => &ids.approve,
            DecisionPrimary::Answer => &ids.answer,
        };
        buttons.push(json!({
            "id": format!("{id}-{mid}"), "component": "Button",
            "props": {"label": primary_label(footer.primary), "size": "sm", "disabled": !enabled || !primary_ready(entry, footer.primary), "loading": entry.answering},
            "on": {"press": action("primary", json!({"card": mid}))},
        }));
        children.push(json!({"id": format!("ny-{mid}-footer"), "component": "Stack", "props": {"direction": "horizontal", "align": "center", "gap": "sm"}, "children": buttons}));
    }

    json!({
        "id": format!("{}-{mid}", NEEDS_YOU.test_ids.row), "component": "Box",
        "style": {"display": "flex", "flexDirection": "column", "gap": layout.gap, "padding": layout.padding, "borderRadius": layout.radius, "borderWidth": 1, "borderColor": "$color.border", "backgroundColor": "$color.card"},
        "children": children,
    })
}

/// The page's tree now (the catalogue's parts, the app's install band).
pub(crate) fn tree(input: &NeedsYouInput) -> Value {
    let mut children: Vec<Value> = Vec::new();
    if let Some(installs) = &input.installs {
        children.push(installs.clone());
    }
    if !input.ready {
        // Skeletons, never "Loading…" (feedback-states.json).
        children.push(json!({"id": "needs-you-skeleton", "component": "Skeleton", "props": {"rows": 3, "rowHeight": 120}}));
    } else if input.entries.is_empty() {
        if input.installs.is_none() {
            children.push(json!({"id": "needs-you-empty", "component": "EmptyState", "props": {"icon": "nav-needs-you", "title": NEEDS_YOU.copy.empty, "size": "page"}}));
        }
    } else {
        children.push(json!({
            "id": NEEDS_YOU.test_ids.list, "component": "Stack", "props": {"direction": "vertical"},
            "style": {"gap": NEEDS_YOU.layout.gap},
            "children": input.entries.iter().map(card_node).collect::<Vec<_>>(),
        }));
    }
    json!({
        "id": "needs_you_page", "component": "Stack",
        "props": {"direction": "vertical", "gap": "md"},
        "style": {"padding": "$spacing.lg", "width": "100%"},
        "children": children,
    })
}

struct Watch {
    _subscriptions: Vec<Subscription>,
}

struct NeedsYouPage {
    drafts: Rc<RefCell<HashMap<String, Draft>>>,
    /// The seq of `data.text` (`seeds.text`): moves when the page starts
    /// and when a card's draft goes, so the shell's fields show what will
    /// be sent and an echo never writes over what is typed.
    seed: Rc<std::cell::Cell<u64>>,
    go: crate::ede_docs::Go,
    changed: crate::ede_docs::Changed,
    _watch: Option<Entity<Watch>>,
}

/// `ede_docs::open`'s arm for `needs-you`.
pub(crate) fn open(key: &str, go: crate::ede_docs::Go, changed: crate::ede_docs::Changed, cx: &mut App) -> Option<Box<dyn crate::ede_docs::DocPage>> {
    if key != PAGE {
        return None;
    }
    let store = Store::try_global(cx).map(|store| (store.collections().clone(), store.state()));
    let watch = store.map(|(collections, state)| {
        let changed = changed.clone();
        cx.new(move |cx: &mut Context<Watch>| {
            let on_change = move |_: &mut Watch, cx: &mut Context<Watch>| changed(cx);
            let mut subscriptions = collections.observe_all_with(cx, on_change.clone());
            subscriptions.push(cx.observe(&state, {
                let on_change = on_change.clone();
                move |this: &mut Watch, _, cx| on_change(this, cx)
            }));
            subscriptions.push(cx.observe_global::<crate::install_approval::InstallTrustTick>(move |this: &mut Watch, cx| on_change(this, cx)));
            Watch { _subscriptions: subscriptions }
        })
    });
    Some(Box::new(NeedsYouPage { drafts: Rc::default(), seed: Rc::new(std::cell::Cell::new(next_seed())), go, changed, _watch: watch }))
}

/// A seq no page used yet, in this holder or an earlier one (a page
/// evicted and opened again, or a restarted holder, seeds its empty drafts
/// over the shell's old text): the process's start in ms, counting up.
fn next_seed() -> u64 {
    static BASE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    static SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let base = *BASE.get_or_init(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_millis() as u64));
    base + SEED.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The installs band now: the waiting state, else the rows (titled with
/// the team-mates' names), else none.
fn installs(cx: &App) -> Option<Value> {
    let snapshot = crate::install_approval::snapshot(cx)?;
    if snapshot.waiting() {
        return Some(crate::install_approval::waiting_tree(snapshot.code.as_deref().unwrap_or_default()));
    }
    if snapshot.rows.is_empty() {
        return None;
    }
    let names: Vec<(String, String)> =
        Store::try_global(cx).map(|store| store.collections().users.read(cx).iter().filter_map(|user| Some((user.id.clone(), user.name.clone()?))).collect()).unwrap_or_default();
    let name_of = |user_id: &str| names.iter().find(|(id, _)| id == user_id).map(|(_, name)| name.clone());
    Some(crate::install_approval::pending_tree(&snapshot.rows, &|row| crate::install_approval::row_title(row, &name_of)))
}

impl NeedsYouPage {
    fn entry(&self, row: &NeedsYouRow, cx: &mut App) -> Entry {
        let card = Store::global(cx).collections().messages.read(cx).get(&row.message_id).and_then(domain::session_tree::ask_card_row);
        let model = card.as_ref().map(|card| crate::decision_card::model_of(card, cx));
        Entry {
            row: row.clone(),
            card,
            model,
            draft: self.drafts.borrow().get(&row.message_id).cloned().unwrap_or_default(),
            answering: crate::session_chat::answering(&row.message_id, cx),
        }
    }

    fn input(&self, cx: &mut App) -> NeedsYouInput {
        let ready = Store::try_global(cx).is_some_and(|store| store.collections().sessions.read(cx).is_ready());
        let rows = if ready { crate::needs_you::rows_in_all_teams(cx) } else { Rc::new(Vec::new()) };
        // Drafts of cards no longer waiting go.
        let before = self.drafts.borrow().len();
        self.drafts.borrow_mut().retain(|id, _| rows.iter().any(|row| &row.message_id == id));
        if self.drafts.borrow().len() != before {
            self.seed.set(next_seed());
        }
        let entries = rows.iter().map(|row| self.entry(row, cx)).collect();
        NeedsYouInput { ready, entries, installs: installs(cx) }
    }

    fn draft(&self, mid: &str, f: impl FnOnce(&mut Draft)) {
        f(self.drafts.borrow_mut().entry(mid.to_string()).or_default());
    }

    fn entry_of(&self, mid: &str, cx: &mut App) -> Result<Entry, String> {
        let rows = crate::needs_you::rows_in_all_teams(cx);
        let row = rows.iter().find(|row| row.message_id == mid).ok_or("no longer waiting")?;
        let entry = self.entry(row, cx);
        if entry.answering {
            return Err("already answering".into());
        }
        if entry.card.as_ref().is_some_and(|card_row| has_form(card_row, entry.model.as_ref())) {
            return Err("answered in its chat".into());
        }
        Ok(entry)
    }

    /// The footer's primary: Next, else the answer (Approve / Answer).
    fn primary(&self, mid: &str, cx: &mut App) -> Result<(), String> {
        let entry = self.entry_of(mid, cx)?;
        let (Some(card_row), Some(model)) = (&entry.card, &entry.model) else { return Err("the card is not here".into()) };
        let steps = decision_steps(model.kind, &model.pages);
        let step = entry.draft.step.min(steps.len().saturating_sub(1));
        let footer = decision_footer(model.kind, step as i64, steps.len(), true);
        if !primary_ready(&entry, footer.primary) {
            return Err("not answered yet".into());
        }
        match (footer.primary, card_row) {
            (DecisionPrimary::Next, _) => self.draft(mid, |d| d.step = step + 1),
            (DecisionPrimary::Approve, _) => self.decide(&entry, "approved", cx),
            (DecisionPrimary::Answer, SessionChatRow::Question { multi, .. }) => {
                let labels = entry.draft.answer(card::QUESTION_KEY, *multi);
                let input = api::sessions::AnswerInput {
                    message_id: mid.to_string(),
                    answer: Some(labels.join(&domain::plan_card::PLAN_CARD.answer_text.joiner)),
                    answers: Some(json!(labels)),
                    ..Default::default()
                };
                crate::session_chat::answer_card(input, cx);
            }
            _ => return Err("nothing to send".into()),
        }
        Ok(())
    }

    /// A plan's decision with its answers and notes (`plan_card::send_plan`).
    fn decide(&self, entry: &Entry, decision: &str, cx: &mut App) {
        let questions = entry.model.as_ref().map(|m| m.questions.clone()).unwrap_or_default();
        let answers = entry.draft.plan_answers(&questions);
        let feedback = entry.draft.notes();
        let input = api::sessions::AnswerInput {
            message_id: entry.row.message_id.clone(),
            decision: Some(decision.to_string()),
            feedback: (!feedback.is_empty()).then_some(feedback),
            answers: (!answers.is_empty()).then(|| json!(answers)),
            ..Default::default()
        };
        crate::session_chat::answer_card(input, cx);
    }

    fn secondary(&self, mid: &str, cx: &mut App) -> Result<(), String> {
        let entry = self.entry_of(mid, cx)?;
        match entry.card {
            Some(SessionChatRow::Plan { .. }) if entry.model.as_ref().is_some_and(|m| decision_steps(m.kind, &m.pages).len() == entry.draft.step + 1) => self.decide(&entry, "rejected", cx),
            Some(_) => crate::session_chat::dismiss_card(mid.to_string(), cx),
            None => return Err("the card is not here".into()),
        }
        Ok(())
    }

    /// An install's Approve / Remove: the shell's own press path
    /// (`session_holder::run_command`: the login's account, the row AND the
    /// code the person compared, as the pin store yields them).
    fn install(&self, approve: bool, id: &str, code: &str, cx: &mut App) -> Result<(), String> {
        if crate::install_approval::dev_specimen().is_some() {
            return Ok(());
        }
        let account = Store::global(cx).session(cx).account_id().map(str::to_string).ok_or("signed out")?;
        let (install, code) = (id.to_string(), code.to_string());
        crate::session_holder::run_command(
            if approve { api::holder::Command::Approve { account, install, code } } else { api::holder::Command::Remove { account, install, code } },
            cx,
        );
        Ok(())
    }
}

/// The drafts' texts as the Textareas bind them (`/text/<card>/<slot>`):
/// what the shell shows is what an answer sends.
fn texts(input: &NeedsYouInput) -> Value {
    let mut out = serde_json::Map::new();
    for entry in &input.entries {
        let questions = entry.model.as_ref().map(|m| m.questions.as_slice()).unwrap_or_default();
        let slots: serde_json::Map<String, Value> = entry
            .draft
            .text
            .iter()
            .map(|(slot, text)| (if slot == NOTES { NOTES.to_string() } else { slot_index(questions, slot) }, json!(text)))
            .collect();
        out.insert(entry.row.message_id.clone(), Value::Object(slots));
    }
    Value::Object(out)
}

/// `/text/<card>/<slot>` → (card, slot) as the draft keys it.
fn text_slot(path: &str, questions: impl FnOnce(&str) -> Vec<PlanQuestion>) -> Option<(String, String)> {
    let rest = path.strip_prefix("/text/")?;
    let (mid, slot) = rest.rsplit_once('/')?;
    let slot = match slot {
        "q" => card::QUESTION_KEY.to_string(),
        NOTES => NOTES.to_string(),
        index => questions(mid).get(index.parse::<usize>().ok()?)?.id.clone(),
    };
    Some((mid.to_string(), slot))
}

impl crate::ede_docs::DocPage for NeedsYouPage {
    fn doc(&self, cx: &mut App) -> Value {
        if crate::queries::active_account(cx).is_none() {
            return Value::Null;
        }
        let input = self.input(cx);
        json!({"surfaceId": SURFACE_ID, "root": tree(&input), "data": {"text": texts(&input)}, "seeds": {"text": self.seed.get()}})
    }

    fn event(&self, event: DocEvent, cx: &mut App) -> Result<(), String> {
        match event {
            DocEvent::Input { path, value, .. } => {
                let Some(path) = path else { return Ok(()) };
                let questions = |mid: &str| {
                    let rows = crate::needs_you::rows_in_all_teams(cx);
                    rows.iter().find(|row| row.message_id == mid).map(|row| self.entry(row, cx)).and_then(|e| e.model).map(|m| m.questions).unwrap_or_default()
                };
                let Some((mid, slot)) = text_slot(&path, questions) else { return Ok(()) };
                let typed = value.as_str().unwrap_or_default().to_string();
                self.draft(&mid, |d| {
                    d.text.insert(slot, typed);
                });
                // The primary's state follows what is typed.
                (self.changed)(cx);
                Ok(())
            }
            DocEvent::Action { name, context, payload, .. } => {
                let mid = context["card"].as_str().unwrap_or_default().to_string();
                match name.as_str() {
                    "open" => {
                        let key = context["key"].as_str().filter(|k| !k.is_empty()).ok_or("no chat")?;
                        (self.go)(key.to_string(), cx);
                    }
                    "pick" => {
                        let entry = self.entry_of(&mid, cx)?;
                        let slot = context["slot"].as_str().unwrap_or_default().to_string();
                        let multi = context["multi"].as_bool().unwrap_or(false);
                        let options: Vec<String> = match (&entry.card, &entry.model) {
                            (Some(SessionChatRow::Question { options, .. }), _) => options.iter().map(|o| o.label.clone()).collect(),
                            (_, Some(model)) => model.questions.iter().find(|q| q.id == slot).map(|q| q.options.iter().map(|o| o.label.clone()).collect()).unwrap_or_default(),
                            _ => Vec::new(),
                        };
                        let value = payload.as_ref().and_then(|p| p.get("value")).cloned().unwrap_or(Value::Null);
                        self.draft(&mid, |d| {
                            let picked = d.picks.get(&slot).cloned().unwrap_or_default();
                            let next = if multi {
                                let label = context["label"].as_str().unwrap_or_default();
                                let on = value.as_bool().unwrap_or(!picked.iter().any(|p| p == label));
                                if on == picked.iter().any(|p| p == label) { picked } else { card::toggle_pick(&picked, label, true, &options) }
                            } else {
                                value.as_str().filter(|label| options.iter().any(|o| o == label)).map(|label| vec![label.to_string()]).unwrap_or_default()
                            };
                            d.picks.insert(slot, next);
                        });
                        (self.changed)(cx);
                    }
                    "step" => {
                        let to = context["to"].as_u64().ok_or("no step")? as usize;
                        self.draft(&mid, |d| d.step = to);
                        (self.changed)(cx);
                    }
                    "primary" => {
                        self.primary(&mid, cx)?;
                        (self.changed)(cx);
                    }
                    "secondary" => {
                        self.secondary(&mid, cx)?;
                        (self.changed)(cx);
                    }
                    crate::install_approval::EVENT_APPROVE | crate::install_approval::EVENT_REMOVE => {
                        let id = context["id"].as_str().ok_or("no install")?;
                        let code = context["code"].as_str().ok_or("no code")?;
                        self.install(name == crate::install_approval::EVENT_APPROVE, id, code, cx)?;
                        (self.changed)(cx);
                    }
                    other => return Err(format!("Needs you has no `{other}`")),
                }
                Ok(())
            }
        }
    }
}

/// The demo's (the goldens') page: an install waiting for approval, a plan
/// with a question on its first page and a question with its options.
#[cfg(test)]
pub(crate) fn demo_input() -> NeedsYouInput {
    use domain::decision_card::{DecisionPage, DecisionPageQuestion};
    use domain::needs_you::{NeedsYouKind, NeedsYouOpens};
    let row = |id: &str, kind, opens, title: &str, chat: &str, age: &str| NeedsYouRow {
        message_id: id.into(),
        session_id: "demo-session".into(),
        root_id: "demo-session".into(),
        kind,
        opens,
        title: title.into(),
        chat: chat.into(),
        meta: String::new(),
        age: age.into(),
        created_at: String::new(),
    };
    let option = |label: &str, description: Option<&str>| QuestionOption { label: label.into(), description: description.map(String::from), attachment_id: None };
    let question = PlanQuestion { id: "q1".into(), prompt: "Where should the inbox live?".into(), multi: false, custom: true, options: vec![option("In the bell", Some("Next to the desktop's notifications")), option("A tray of its own", None)] };
    let plan_pages = vec![
        DecisionPage { title: Some("One tray for the inbox".into()), text: Some("The bell lists the accounts' unread inbox next to the desktop's notifications; a row opens the shell's chat.".into()), question: Some(DecisionPageQuestion { id: "q1".into(), prompt: question.prompt.clone() }), ..DecisionPage::default() },
        DecisionPage { title: Some("Toasts".into()), text: Some("A new entry toasts once; the app raises no second notification.".into()), ..DecisionPage::default() },
    ];
    let plan_model = DecisionModel { kind: DecisionKind::Plan, pages: plan_pages, questions: vec![question.clone()], title: "Plan: one tray for the inbox".into() };
    let plan_card = SessionChatRow::Plan {
        id: "m1".into(),
        session_id: "demo-session".into(),
        plan: String::new(),
        questions: vec![question],
        pages: Vec::new(),
        surface: None,
        decision: None,
        fresh: false,
        answers: None,
        feedback: None,
        surface_data: None,
        withdrawn: None,
        withdrawn_reason: None,
        title: Some("Plan: one tray for the inbox".into()),
    };
    let options = vec![option("main", None), option("release/1.4", None)];
    let question_card = SessionChatRow::Question {
        id: "m2".into(),
        session_id: "demo-session".into(),
        question: "Which branch should the release cut from?".into(),
        options: options.clone(),
        custom: true,
        multi: false,
        surface: None,
        answer: None,
        answers: None,
        surface_data: None,
        answered: false,
        dismissed: None,
        elicitation: None,
        withdrawn: None,
        withdrawn_reason: None,
    };
    let question_model = DecisionModel { kind: DecisionKind::Question, pages: vec![DecisionPage::default()], questions: Vec::new(), title: "Which branch should the release cut from?".into() };
    let mut picked = Draft::default();
    picked.picks.insert("q1".into(), vec!["In the bell".into()]);
    let installs = crate::install_approval::specimen_snapshot("install-approval");
    NeedsYouInput {
        ready: true,
        installs: Some(crate::install_approval::pending_tree(&installs.rows[..1], &|row| crate::install_approval::row_title(row, &|_| Some("Mira".into())))),
        entries: vec![
            Entry { row: row("m1", NeedsYouKind::Plan, NeedsYouOpens::Plan, "Plan: one tray for the inbox", "EDE-65 tray · Feedback", "3m"), card: Some(plan_card), model: Some(plan_model), draft: picked, answering: false },
            Entry { row: row("m2", NeedsYouKind::Question, NeedsYouOpens::Card, "Which branch should the release cut from?", "Release 1.4 · Side project", "1h"), card: Some(question_card), model: Some(question_model), draft: Draft::default(), answering: false },
        ],
    }
}

/// The demo page's document (the goldens', `holder-docs.json`).
#[cfg(test)]
pub(crate) fn demo_doc() -> Value {
    let input = demo_input();
    json!({"surfaceId": SURFACE_ID, "root": tree(&input), "data": {"text": texts(&input)}, "seeds": {"text": 1}})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(node: &'a Value, id: &str) -> Option<&'a Value> {
        if node["id"] == id {
            return Some(node);
        }
        node["children"].as_array().into_iter().flatten().chain(node["slots"].as_object().into_iter().flat_map(|s| s.values())).find_map(|child| find(child, id))
    }

    #[test]
    fn every_card_answers_in_place() {
        let input = demo_input();
        let root = tree(&input);
        assert!(serde_json::from_value::<eui_core::NestedNode>(root.clone()).is_ok(), "a tree the view takes");
        assert!(find(&root, "pending-installs").is_some(), "the installs band on top");
        let ids = &DECISION_CARD.test_ids;
        // The plan's first page: its question picked, so Next goes.
        let next = find(&root, &format!("{}-m1", ids.next)).expect("the plan pages on");
        assert_eq!(next["props"]["disabled"], false);
        assert_eq!(find(&root, "ny-m1-q0-options").unwrap()["props"]["value"], "In the bell");
        assert_eq!(find(&root, &format!("{}-m1", ids.counter)).unwrap()["props"]["text"], decision_counter(0, 3).unwrap(), "two pages and Review");
        // The question: Answer waits for a pick or a text.
        let answer = find(&root, &format!("{}-m2", ids.answer)).expect("the question answers");
        assert_eq!(answer["props"]["disabled"], true);
        assert!(find(&root, &format!("{}-m2", ids.dismiss)).is_some());
        assert_eq!(find(&root, &format!("{}-m2-button", ids.open_chat)).unwrap()["on"]["press"]["event"]["context"]["key"], "chat:demo-session");
    }

    #[test]
    fn the_review_step_approves_with_the_notes() {
        let mut input = demo_input();
        input.entries[0].draft.step = 2;
        let root = tree(&input);
        let ids = &DECISION_CARD.test_ids;
        assert!(find(&root, &format!("{}-m1", ids.notes)).is_some(), "the notes field");
        assert_eq!(find(&root, &format!("{}-m1", ids.approve)).unwrap()["props"]["disabled"], false, "every question answered");
        assert!(find(&root, &format!("{}-m1", ids.request_changes)).is_some());
        assert_eq!(find(&root, &format!("{}-m1-0", ids.review_row)).unwrap()["props"]["value"], "In the bell");
    }

    #[test]
    fn a_text_slot_names_its_question() {
        let questions = |_: &str| vec![PlanQuestion { id: "qa".into(), prompt: String::new(), multi: false, custom: true, options: Vec::new() }];
        assert_eq!(text_slot("/text/m1/0", questions), Some(("m1".into(), "qa".into())));
        assert_eq!(text_slot("/text/m1/q", questions), Some(("m1".into(), card::QUESTION_KEY.into())));
        assert_eq!(text_slot("/text/m1/notes", questions), Some(("m1".into(), NOTES.into())));
        assert_eq!(text_slot("/text/m1/7", questions), None);
        assert_eq!(text_slot("/other", questions), None);
    }

    #[test]
    fn the_document_shows_the_texts_an_answer_sends() {
        let mut input = demo_input();
        input.entries[0].draft.text.insert("q1".into(), "the tray".into());
        input.entries[0].draft.text.insert(NOTES.into(), "ship it".into());
        input.entries[1].draft.text.insert(card::QUESTION_KEY.into(), "release/1.4".into());
        let texts = texts(&input);
        assert_eq!(texts["m1"]["0"], "the tray", "a plan question's text binds its index");
        assert_eq!(texts["m1"][NOTES], "ship it");
        assert_eq!(texts["m2"]["q"], "release/1.4");
    }

    #[test]
    fn a_card_with_a_form_only_opens_its_chat() {
        let mut input = demo_input();
        if let Some(SessionChatRow::Question { surface, .. }) = &mut input.entries[1].card {
            *surface = domain::session_tree::card_surface(Some(&json!({"version": "1.0", "root": {"id": "f", "component": "Box"}})));
            assert!(surface.is_some());
        }
        let root = tree(&input);
        let ids = &DECISION_CARD.test_ids;
        assert!(find(&root, &format!("{}-m2", ids.answer)).is_none(), "no in-place footer");
        assert!(find(&root, "ny-m2-q").is_none(), "no in-place question");
        assert!(find(&root, &format!("{}-m2-button", ids.open_chat)).is_some(), "Open chat stays");
        assert!(find(&root, &format!("{}-m1", ids.next)).is_some(), "a card without a form still answers here");
    }

    #[test]
    fn nothing_waits_is_the_empty_state() {
        let root = tree(&NeedsYouInput { ready: true, ..NeedsYouInput::default() });
        assert_eq!(find(&root, "needs-you-empty").unwrap()["props"]["title"], NEEDS_YOU.copy.empty);
        assert!(find(&tree(&NeedsYouInput::default()), "needs-you-skeleton").is_some());
    }
}
