//! THE Dock (`domain::dock`, dock.json): the cards over the composer, their
//! pile and the chat's one Queue card. Port replaced: Android `Dock`
//! (P5a, #EXP-2493); iOS `Dock` in P5b.

use domain::dock as d;

use crate::{guard, int, DcResult};

// ── the spec ─────────────────────────────────────────────────────────────

/// dock.json minus its cases: copy, icon concepts, test ids, the pile, the
/// sheet, the card order and the timings.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DcDockSpec {
    pub queued_one: String,
    pub queued_many: String,
    pub questions_one: String,
    pub questions_many: String,
    pub close: String,
    pub show_all: String,
    pub watches: String,
    pub cancel_watch: String,
    pub icon_plan: String,
    pub icon_question: String,
    pub icon_tasks: String,
    pub icon_queued: String,
    pub icon_open: String,
    pub icon_close: String,
    pub icon_suggestions: String,
    pub icon_watches: String,
    pub test_id_dock: String,
    pub test_id_pile: String,
    pub test_id_card: String,
    pub test_id_sheet: String,
    pub test_id_sheet_body: String,
    pub test_id_sheet_footer: String,
    pub test_id_close: String,
    pub stack_peek: f64,
    pub stack_scale_step: f64,
    pub stack_visible: i64,
    pub stack_gap: f64,
    pub sheet_max_height_fraction: f32,
    pub sheet_radius: f32,
    pub order: Vec<String>,
    pub auto_open_grace_ms: i64,
    pub probe_deadline_ms: i64,
    pub closed_queue_ttl_ms: i64,
}

/// The fixture's decimal (`0.05`), not the f32's binary neighbour
/// (`0.0500000007…`): the pile's scale reads the same as the port's.
fn widen(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}

/// The whole spec, read once by the platform.
#[uniffi::export]
pub fn dock_spec() -> DcResult<DcDockSpec> {
    guard(|| {
        let spec = &*d::DOCK;
        Ok(DcDockSpec {
            queued_one: spec.copy.queued.one.clone(),
            queued_many: spec.copy.queued.many.clone(),
            questions_one: spec.copy.questions.one.clone(),
            questions_many: spec.copy.questions.many.clone(),
            close: spec.copy.close.clone(),
            show_all: spec.copy.show_all.clone(),
            watches: spec.copy.watches.clone(),
            cancel_watch: spec.copy.cancel_watch.clone(),
            icon_plan: spec.icons.plan.clone(),
            icon_question: spec.icons.question.clone(),
            icon_tasks: spec.icons.tasks.clone(),
            icon_queued: spec.icons.queued.clone(),
            icon_open: spec.icons.open.clone(),
            icon_close: spec.icons.close.clone(),
            icon_suggestions: spec.icons.suggestions.clone(),
            icon_watches: spec.icons.watches.clone(),
            test_id_dock: spec.test_ids.dock.clone(),
            test_id_pile: spec.test_ids.pile.clone(),
            test_id_card: spec.test_ids.card.clone(),
            test_id_sheet: spec.test_ids.sheet.clone(),
            test_id_sheet_body: spec.test_ids.sheet_body.clone(),
            test_id_sheet_footer: spec.test_ids.sheet_footer.clone(),
            test_id_close: spec.test_ids.close.clone(),
            stack_peek: widen(spec.stack.peek),
            stack_scale_step: widen(spec.stack.scale_step),
            stack_visible: int(spec.stack.visible),
            stack_gap: widen(spec.stack.gap),
            sheet_max_height_fraction: spec.sheet.max_height_fraction,
            sheet_radius: spec.sheet.radius,
            order: spec.order.clone(),
            auto_open_grace_ms: spec.auto_open_grace_ms as i64,
            probe_deadline_ms: d::PROBE_DEADLINE_MS as i64,
            closed_queue_ttl_ms: d::CLOSED_QUEUE_TTL_MS as i64,
        })
    })
}

// ── the cards ────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcDockKind {
    Plan,
    Question,
    Tasks,
    Queued,
    Watches,
    Suggestions,
    Banner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcDockTint {
    Plan,
    Question,
    Muted,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDockQueueItem {
    pub label: String,
    pub description: Option<String>,
}

/// THE Queue's collapsed facts (task-queue.json `taskQueue`): the todo
/// group's title and items, the completed group's title.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDockQueue {
    pub todo_title: String,
    pub items: Vec<DcDockQueueItem>,
    pub completed_title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDockEntry {
    pub id: String,
    pub text: String,
}

/// waits.json `waitsView(..).strip`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDockStrip {
    pub caption: String,
    pub title: String,
    pub meta: Option<String>,
}

/// What a host hands the Dock.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcDockSource {
    /// A waiting plan (`plan`) or question; `questions` = a plan's count.
    Ask { id: String, plan: bool, text: String, session_name: Option<String>, questions: i64, created_at: i64 },
    Tasks { queue: Option<DcDockQueue>, session_name: Option<String> },
    Queued { messages: Vec<DcDockEntry> },
    /// `watches` = (id, label) of each watch.
    Watches { watches: Vec<DcDockEntry>, strip: Option<DcDockStrip> },
    Suggestions { id: String, label: String, caption: Option<String>, title: String, open: i64 },
    Banner { id: String, icon: String, label: String, text: String, tone: DcDockTint, action: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDockRow {
    pub id: String,
    pub kind: DcDockKind,
    pub tint: DcDockTint,
    pub icon: String,
    pub label: String,
    pub caption: Option<String>,
    pub meta: Option<String>,
    pub title: String,
    pub expandable: bool,
    pub action: Option<String>,
}

fn tint_in(tint: DcDockTint) -> d::DockTint {
    match tint {
        DcDockTint::Plan => d::DockTint::Plan,
        DcDockTint::Question => d::DockTint::Question,
        DcDockTint::Muted => d::DockTint::Muted,
        DcDockTint::Warning => d::DockTint::Warning,
    }
}

fn tint_out(tint: d::DockTint) -> DcDockTint {
    match tint {
        d::DockTint::Plan => DcDockTint::Plan,
        d::DockTint::Question => DcDockTint::Question,
        d::DockTint::Muted => DcDockTint::Muted,
        d::DockTint::Warning => DcDockTint::Warning,
    }
}

fn kind_in(kind: DcDockKind) -> d::DockKind {
    match kind {
        DcDockKind::Plan => d::DockKind::Plan,
        DcDockKind::Question => d::DockKind::Question,
        DcDockKind::Tasks => d::DockKind::Tasks,
        DcDockKind::Queued => d::DockKind::Queued,
        DcDockKind::Watches => d::DockKind::Watches,
        DcDockKind::Suggestions => d::DockKind::Suggestions,
        DcDockKind::Banner => d::DockKind::Banner,
    }
}

fn kind_out(kind: d::DockKind) -> DcDockKind {
    match kind {
        d::DockKind::Plan => DcDockKind::Plan,
        d::DockKind::Question => DcDockKind::Question,
        d::DockKind::Tasks => DcDockKind::Tasks,
        d::DockKind::Queued => DcDockKind::Queued,
        d::DockKind::Watches => DcDockKind::Watches,
        d::DockKind::Suggestions => DcDockKind::Suggestions,
        d::DockKind::Banner => DcDockKind::Banner,
        // The app editor's chat card: built by the editor, never a row here.
        d::DockKind::Chat => unreachable!("dock_rows never builds a chat card"),
    }
}

fn count(n: i64) -> usize {
    usize::try_from(n).unwrap_or(0)
}

fn source_in(source: DcDockSource) -> d::DockSource {
    match source {
        DcDockSource::Ask { id, plan: true, text, session_name, questions, created_at } => {
            d::DockSource::Plan { id, text, session_name, questions: count(questions), created_at }
        }
        DcDockSource::Ask { id, plan: false, text, session_name, created_at, .. } => {
            d::DockSource::Question { id, text, session_name, created_at }
        }
        DcDockSource::Tasks { queue, session_name } => d::DockSource::Tasks {
            session_name,
            queue: queue.map(|queue| d::DockQueue {
                todo: d::DockQueueTodo {
                    title: queue.todo_title,
                    items: queue
                        .items
                        .into_iter()
                        .map(|item| d::DockQueueItem { label: item.label, description: item.description, state: String::new() })
                        .collect(),
                },
                completed: queue.completed_title.map(|title| d::DockQueueCompleted { title }),
            }),
        },
        DcDockSource::Queued { messages } => d::DockSource::Queued {
            messages: messages.into_iter().map(|m| d::DockQueuedMessage { id: m.id, text: m.text }).collect(),
        },
        DcDockSource::Watches { watches, strip } => d::DockSource::Watches {
            watches: watches.into_iter().map(|w| d::DockWatch { id: w.id, label: w.text }).collect(),
            strip: strip.map(|s| domain::waits::WaitStrip { caption: s.caption, title: s.title, meta: s.meta }),
        },
        DcDockSource::Suggestions { id, label, caption, title, open } => {
            d::DockSource::Suggestions { id, label, caption, title, open: count(open) }
        }
        DcDockSource::Banner { id, icon, label, text, tone, action } => {
            d::DockSource::Banner { id, icon, label, text, tone: tint_in(tone), action }
        }
    }
}

fn row_out(row: d::DockRow) -> DcDockRow {
    DcDockRow {
        id: row.id,
        kind: kind_out(row.kind),
        tint: tint_out(row.tint),
        icon: row.icon,
        label: row.label,
        caption: row.caption,
        meta: row.meta,
        title: row.title,
        expandable: row.expandable,
        action: row.action,
    }
}

/// The cards in the Dock's order (Android `Dock.dockRows`).
#[uniffi::export]
pub fn dock_rows(sources: Vec<DcDockSource>) -> DcResult<Vec<DcDockRow>> {
    guard(|| {
        let sources: Vec<d::DockSource> = sources.into_iter().map(source_in).collect();
        Ok(d::dock_rows(&sources).into_iter().map(row_out).collect())
    })
}

// ── the band ─────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcDockMode {
    None,
    Single,
    Pile,
    Fanned,
}

/// A card as the band reads it: its id and whether a tap opens its sheet.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDockCard {
    pub id: String,
    pub expandable: bool,
}

/// `dock(rows, expanded, openId)` without the rows (the caller keeps its
/// own): the mode, the open sheet's card, the piled cards out of sight.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDockLayout {
    pub mode: DcDockMode,
    pub front_id: Option<String>,
    pub open_id: Option<String>,
    pub hidden: i64,
}

/// The band (Android `Dock.dock`): only the cards' ids and expandability
/// cross, never their text.
#[uniffi::export]
pub fn dock_layout(cards: Vec<DcDockCard>, expanded: bool, open_id: Option<String>) -> DcResult<DcDockLayout> {
    guard(|| {
        let rows: Vec<d::DockRow> = cards
            .into_iter()
            .map(|card| d::DockRow {
                id: card.id,
                kind: d::DockKind::Banner,
                tint: d::DockTint::Muted,
                icon: String::new(),
                label: String::new(),
                caption: None,
                meta: None,
                title: String::new(),
                expandable: card.expandable,
                action: None,
            })
            .collect();
        let view = d::dock(&rows, expanded, open_id.as_deref());
        Ok(DcDockLayout {
            mode: match view.mode {
                d::DockMode::None => DcDockMode::None,
                d::DockMode::Single => DcDockMode::Single,
                d::DockMode::Pile => DcDockMode::Pile,
                d::DockMode::Fanned => DcDockMode::Fanned,
            },
            front_id: view.front_id,
            open_id: view.open_id,
            hidden: int(view.hidden),
        })
    })
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDockKindCard {
    pub id: String,
    pub kind: DcDockKind,
}

/// The ask that just arrived, front-most first (`autoOpenCases`).
#[uniffi::export]
pub fn dock_auto_open(previous: Vec<String>, cards: Vec<DcDockKindCard>) -> DcResult<Option<String>> {
    guard(|| Ok(d::dock_auto_open(&previous, cards.iter().map(|card| (card.id.as_str(), kind_in(card.kind))))))
}

// ── suggested tasks ──────────────────────────────────────────────────────

/// One suggestions row: its id, header and items as (state, title).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDockSuggestionsRow {
    pub id: String,
    pub header: String,
    pub items: Vec<DcDockEntry>,
}

/// EXP-1323's rows with an open item as `Suggestions` sources
/// (`suggestionCases`); in a [`DcDockEntry`] item, `id` = the state and
/// `text` = the title.
#[uniffi::export]
pub fn dock_suggestion_sources(rows: Vec<DcDockSuggestionsRow>) -> DcResult<Vec<DcDockSource>> {
    guard(|| {
        let rows: Vec<d::DockSuggestionsRow> = rows
            .into_iter()
            .map(|row| d::DockSuggestionsRow {
                id: row.id,
                header: row.header,
                items: row.items.into_iter().map(|item| d::DockSuggestionItem { state: item.id, title: item.text }).collect(),
            })
            .collect();
        Ok(d::suggestion_sources(&rows)
            .into_iter()
            .filter_map(|source| match source {
                d::DockSource::Suggestions { id, label, caption, title, open } => {
                    Some(DcDockSource::Suggestions { id, label, caption, title, open: int(open) })
                }
                _ => None,
            })
            .collect())
    })
}

// ── the chat's one Queue card (#EXP-1545, #EXP-1678) ─────────────────────

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcChatQueueCandidate {
    pub session_id: String,
    pub name: String,
    pub root: bool,
    pub ended: bool,
    pub active_at: Option<i64>,
    pub open: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcChatDockQueue {
    pub session_id: String,
    pub session_name: Option<String>,
}

/// Whose Queue the chat's Dock shows (`chatQueueCases`).
#[uniffi::export]
pub fn dock_chat_dock_queue(candidates: Vec<DcChatQueueCandidate>) -> DcResult<Option<DcChatDockQueue>> {
    guard(|| {
        let candidates: Vec<d::ChatQueueCandidate> = candidates
            .into_iter()
            .map(|c| d::ChatQueueCandidate {
                session_id: c.session_id,
                name: c.name,
                root: c.root,
                ended: c.ended,
                active_at: c.active_at,
                open: c.open,
            })
            .collect();
        Ok(d::chat_dock_queue(&candidates).map(|q| DcChatDockQueue { session_id: q.session_id, session_name: q.session_name }))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcChildQueueState {
    Open,
    Closed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcChildStreamPhase {
    Connecting,
    Live,
    Starting,
    Closed,
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcChildStream {
    pub phase: DcChildStreamPhase,
    pub replayed: bool,
    pub attached_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcChatQueueProbe {
    pub session_id: String,
    pub active_at: Option<i64>,
    pub state: DcChildQueueState,
}

fn state_in(state: DcChildQueueState) -> d::ChildQueueState {
    match state {
        DcChildQueueState::Open => d::ChildQueueState::Open,
        DcChildQueueState::Closed => d::ChildQueueState::Closed,
        DcChildQueueState::Unknown => d::ChildQueueState::Unknown,
    }
}

/// The ONE Live child a chat holds a stream on (`chatQueueProbeCases`).
#[uniffi::export]
pub fn dock_chat_queue_probe(root_open: bool, children: Vec<DcChatQueueProbe>) -> DcResult<Option<String>> {
    guard(|| {
        let children: Vec<d::ChatQueueProbe> = children
            .into_iter()
            .map(|c| d::ChatQueueProbe { session_id: c.session_id, active_at: c.active_at, state: state_in(c.state) })
            .collect();
        Ok(d::chat_queue_probe(root_open, &children))
    })
}

/// One Live child's state for the probe (`childStateCases`).
#[uniffi::export]
pub fn dock_chat_queue_child_state(open: bool, remembered: bool, stream: Option<DcChildStream>) -> DcResult<DcChildQueueState> {
    guard(|| {
        let stream = stream.map(|s| d::ChildStream {
            phase: match s.phase {
                DcChildStreamPhase::Connecting => d::ChildStreamPhase::Connecting,
                DcChildStreamPhase::Live => d::ChildStreamPhase::Live,
                DcChildStreamPhase::Starting => d::ChildStreamPhase::Starting,
                DcChildStreamPhase::Closed => d::ChildStreamPhase::Closed,
                DcChildStreamPhase::Ended => d::ChildStreamPhase::Ended,
            },
            replayed: s.replayed,
            attached_ms: u64::try_from(s.attached_ms).unwrap_or(0),
        });
        Ok(match d::chat_queue_child_state(open, remembered, stream) {
            d::ChildQueueState::Open => DcChildQueueState::Open,
            d::ChildQueueState::Closed => DcChildQueueState::Closed,
            d::ChildQueueState::Unknown => DcChildQueueState::Unknown,
        })
    })
}
