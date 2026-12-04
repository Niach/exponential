//! #EXP-2443: THE "Waiting on" view ×4 (`packages/domain-contract/src/waits.ts`'s
//! twin, iOS ExpCore `Waits.swift`, Android `domain/Waits.kt`): what a session
//! waits on, the Dock's `watches` strip and its sheet. Every row is resolved
//! LIVE from the rows the host already syncs (the watch's stored `label` is
//! only the fallback). [`waits_surface`] = the sheet body + its pinned footer
//! as ONE genUI document the IDE's painter draws. Byte-locked by
//! `fixtures/waits.json` (`cases`, `surfaceCases`); pure.

use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

const WAITS_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/waits.json");

#[derive(Debug, Clone, Deserialize)]
pub struct Plural {
    pub one: String,
    pub other: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerSection {
    pub sessions: String,
    pub pull_requests: String,
    pub issues: String,
    pub times: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerSectionCount {
    pub sessions: Plural,
    pub pull_requests: Plural,
    pub issues: Plural,
    pub times: Plural,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StripCopy {
    pub needs_one: String,
    pub needs_many: String,
    pub working: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChecksText {
    pub pending: String,
    pub running: String,
    pub success: String,
    pub failure: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PrText {
    pub open: String,
    pub draft: String,
    pub merged: String,
    pub closed: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OpenText {
    pub session: String,
    pub pr: String,
    pub issue: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitsCopy {
    pub sections: PerSection,
    pub counts: PerSectionCount,
    pub strip: StripCopy,
    pub needs_input: String,
    pub working: String,
    pub idle: String,
    pub ended: String,
    pub session: String,
    pub pull_request: String,
    pub checks: ChecksText,
    pub pr: PrText,
    pub wakes_on_checks: String,
    pub wakes_on_close: String,
    pub wakes_on_status: String,
    pub wakes_on_any_move: String,
    pub wakes_in: String,
    pub due: String,
    pub minutes: String,
    pub hours: String,
    pub days: String,
    pub age_now: String,
    pub open: OpenText,
    pub stop: String,
    pub bulk: String,
    pub bulk_folded: String,
    pub show_more: String,
    pub search: String,
    pub no_match: String,
    pub stopped: String,
    pub stop_failed: String,
    pub more: String,
    pub search_label: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SessionIcons {
    pub needs_input: String,
    pub working: String,
    pub idle: String,
    pub ended: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitsIcons {
    pub session: SessionIcons,
    pub unknown_session: String,
    pub pull_request: String,
    pub pr: PrText,
    pub checks: ChecksText,
    pub issue: String,
    pub time: String,
    pub menu: String,
    pub open: String,
    pub stop: String,
    pub no_match: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WaitsEvents {
    pub open: String,
    pub menu: String,
    pub search: String,
    pub more: String,
    pub bulk: String,
    pub toggle: String,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitsRules {
    pub fold_above: usize,
    pub fold_rows: usize,
    pub idle_minutes: i64,
    pub soon_minutes: i64,
}

/// `fixtures/waits.json` minus its cases.
#[derive(Debug, Clone, Deserialize)]
pub struct WaitsSpec {
    pub copy: WaitsCopy,
    pub icons: WaitsIcons,
    pub events: WaitsEvents,
    pub rules: WaitsRules,
}

pub static WAITS: LazyLock<WaitsSpec> = LazyLock::new(|| serde_json::from_str(WAITS_JSON).expect("waits.json parses"));

// ---------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------

/// One `sessions.watching` entry. `kind` = session | pr_checks | pr_closed |
/// issue_status | at.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitWatch {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub subject_id: Option<String>,
    pub label: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitSessionState {
    NeedsInput,
    Working,
    Idle,
    Ended,
}

/// A watched session the host can see: `title` = THE display title.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct WaitSession {
    pub id: String,
    pub title: String,
    pub identifier: Option<String>,
    pub state: WaitSessionState,
    pub since: Option<String>,
}

/// A watched PR: `state` open|draft|merged|closed, `checks`
/// pending|running|success|failure|None.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct WaitPullRequest {
    pub id: String,
    pub number: i64,
    pub title: String,
    pub state: String,
    pub checks: Option<String>,
}

/// A watched issue: `status` = the display name, `category` = its anchor.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct WaitIssue {
    pub id: String,
    pub identifier: String,
    pub title: String,
    pub status: String,
    pub category: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WaitSectionKind {
    Sessions,
    PullRequests,
    Issues,
    Times,
}

impl WaitSectionKind {
    pub const ALL: [WaitSectionKind; 4] = [Self::Sessions, Self::PullRequests, Self::Issues, Self::Times];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sessions => "sessions",
            Self::PullRequests => "pullRequests",
            Self::Issues => "issues",
            Self::Times => "times",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitsInput {
    pub watches: Vec<WaitWatch>,
    pub sessions: Vec<WaitSession>,
    pub pull_requests: Vec<WaitPullRequest>,
    pub issues: Vec<WaitIssue>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub expanded: Vec<WaitSectionKind>,
    /// Epoch ms.
    pub now: i64,
}

// ---------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaitMenuItem {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaitTarget {
    /// session | pr | issue
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaitRow {
    /// The watch id (`sessions.unwatch`).
    pub id: String,
    pub kind: String,
    pub icon: String,
    pub identifier: Option<String>,
    /// `None` for a time: the host prints `at` in local time.
    pub title: Option<String>,
    pub at: Option<String>,
    pub subtitle: String,
    /// How long ago the wait was set (`12m`).
    pub meta: Option<String>,
    pub target: Option<WaitTarget>,
    pub menu: Vec<WaitMenuItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaitBulk {
    pub label: String,
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitSection {
    pub kind: WaitSectionKind,
    pub title: String,
    pub count: usize,
    pub open: bool,
    pub rows: Vec<WaitRow>,
    pub more: usize,
    pub more_label: Option<String>,
    pub bulk: Option<WaitBulk>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitStrip {
    pub caption: String,
    pub title: String,
    pub meta: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaitsView {
    pub strip: WaitStrip,
    pub total: usize,
    pub folded: bool,
    pub sections: Vec<WaitSection>,
    pub bulk: Option<WaitBulk>,
}

impl WaitsView {
    pub fn rows(&self) -> impl Iterator<Item = &WaitRow> {
        self.sections.iter().flat_map(|section| section.rows.iter())
    }

    /// The bulk stop wherever it sits (the footer, or the folded Sessions band).
    pub fn any_bulk(&self) -> Option<&WaitBulk> {
        self.bulk.as_ref().or_else(|| self.sections.iter().find_map(|section| section.bulk.as_ref()))
    }
}

// ---------------------------------------------------------------------------
// The view
// ---------------------------------------------------------------------------

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;

fn ms(iso: Option<&str>) -> Option<i64> {
    let iso = iso.filter(|s| !s.is_empty())?;
    chrono::DateTime::parse_from_rfc3339(iso)
        .ok()
        .map(|t| t.timestamp_millis())
        .or_else(|| crate::instant::parse_instant(iso))
}

fn fill(template: &str, values: &[(&str, String)]) -> String {
    let mut out = template.to_string();
    for (key, value) in values {
        out = out.replace(&format!("{{{key}}}"), value);
    }
    out
}

/// `4 min`, `2 h`, `3 d` (at least 1 min).
pub fn wait_duration(delta: i64) -> String {
    let copy = &WAITS.copy;
    let d = delta.max(0);
    if d < HOUR {
        fill(&copy.minutes, &[("n", (d / MIN).max(1).to_string())])
    } else if d < 48 * HOUR {
        fill(&copy.hours, &[("n", (d / HOUR).to_string())])
    } else {
        fill(&copy.days, &[("n", (d / (24 * HOUR)).to_string())])
    }
}

/// `now`, `12m`, `2h`, `3d`.
pub fn wait_age(delta: i64) -> String {
    let d = delta.max(0);
    if d < MIN {
        WAITS.copy.age_now.clone()
    } else if d < HOUR {
        format!("{}m", d / MIN)
    } else if d < 48 * HOUR {
        format!("{}h", d / HOUR)
    } else {
        format!("{}d", d / (24 * HOUR))
    }
}

fn plural(n: usize, forms: &Plural) -> String {
    fill(if n == 1 { &forms.one } else { &forms.other }, &[("n", n.to_string())])
}

fn section_of(kind: &str) -> WaitSectionKind {
    match kind {
        "session" => WaitSectionKind::Sessions,
        "pr_checks" | "pr_closed" => WaitSectionKind::PullRequests,
        "issue_status" => WaitSectionKind::Issues,
        _ => WaitSectionKind::Times,
    }
}

fn state_rank(state: Option<WaitSessionState>) -> u8 {
    match state {
        Some(WaitSessionState::NeedsInput) => 0,
        Some(WaitSessionState::Working) => 1,
        Some(WaitSessionState::Idle) => 2,
        Some(WaitSessionState::Ended) => 3,
        None => 4,
    }
}

fn section_title(kind: WaitSectionKind) -> &'static str {
    let s = &WAITS.copy.sections;
    match kind {
        WaitSectionKind::Sessions => &s.sessions,
        WaitSectionKind::PullRequests => &s.pull_requests,
        WaitSectionKind::Issues => &s.issues,
        WaitSectionKind::Times => &s.times,
    }
}

fn section_count(kind: WaitSectionKind) -> &'static Plural {
    let c = &WAITS.copy.counts;
    match kind {
        WaitSectionKind::Sessions => &c.sessions,
        WaitSectionKind::PullRequests => &c.pull_requests,
        WaitSectionKind::Issues => &c.issues,
        WaitSectionKind::Times => &c.times,
    }
}

struct Built {
    row: WaitRow,
    section: WaitSectionKind,
    rank: u8,
    order: i64,
    state: Option<WaitSessionState>,
    since: Option<i64>,
    search: String,
}

/// A title derived from the linked issue (`#EXP-12 Title`) reads without the
/// identifier the row already leads with.
fn bare_title(title: &str, identifier: Option<&str>) -> String {
    match identifier {
        Some(identifier) => title.strip_prefix(&format!("#{identifier} ")).unwrap_or(title).to_string(),
        None => title.to_string(),
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str().replace('_', " ")),
    }
}

fn menu(target: Option<&WaitTarget>) -> Vec<WaitMenuItem> {
    let copy = &WAITS.copy;
    let stop = WaitMenuItem { value: "stop".into(), label: copy.stop.clone() };
    match target {
        Some(target) => {
            let label = match target.kind.as_str() {
                "session" => &copy.open.session,
                "pr" => &copy.open.pr,
                _ => &copy.open.issue,
            };
            vec![WaitMenuItem { value: "open".into(), label: label.clone() }, stop]
        }
        None => vec![stop],
    }
}

struct Face {
    icon: String,
    identifier: Option<String>,
    title: Option<String>,
    at: Option<String>,
    subtitle: String,
    target: Option<WaitTarget>,
}

fn build(watch: &WaitWatch, input: &WaitsInput) -> Built {
    let (copy, icons) = (&WAITS.copy, &WAITS.icons);
    let created = ms(watch.created_at.as_deref());
    let meta = created.map(|created| wait_age(input.now - created));
    let section = section_of(&watch.kind);
    let done = |face: Face, rank: u8, order: i64, state: Option<WaitSessionState>, since: Option<i64>| -> Built {
        let row = WaitRow {
            id: watch.id.clone(),
            kind: watch.kind.clone(),
            icon: face.icon,
            identifier: face.identifier,
            title: face.title,
            at: face.at,
            subtitle: face.subtitle,
            meta: meta.clone(),
            menu: menu(face.target.as_ref()),
            target: face.target,
        };
        let search = format!(
            "{} {} {}",
            row.identifier.as_deref().unwrap_or(""),
            row.title.as_deref().unwrap_or(""),
            watch.label
        )
        .to_lowercase();
        Built { row, section, rank, order, state, since, search }
    };
    let order = created.unwrap_or(0);
    let subject = watch.subject_id.as_deref();
    match watch.kind.as_str() {
        "session" => {
            let Some(session) = input.sessions.iter().find(|s| Some(s.id.as_str()) == subject) else {
                return done(
                    Face {
                        icon: icons.unknown_session.clone(),
                        identifier: None,
                        title: Some(watch.label.clone()),
                        at: None,
                        subtitle: copy.session.clone(),
                        target: None,
                    },
                    state_rank(None),
                    order,
                    None,
                    None,
                );
            };
            let since = ms(session.since.as_deref());
            let for_how = since.map(|since| format!(" · {}", wait_duration(input.now - since))).unwrap_or_default();
            let (subtitle, icon) = match session.state {
                WaitSessionState::NeedsInput => (copy.needs_input.clone(), &icons.session.needs_input),
                WaitSessionState::Working => (format!("{}{for_how}", copy.working), &icons.session.working),
                WaitSessionState::Idle => (format!("{}{for_how}", copy.idle), &icons.session.idle),
                WaitSessionState::Ended => (copy.ended.clone(), &icons.session.ended),
            };
            done(
                Face {
                    icon: icon.clone(),
                    identifier: session.identifier.clone(),
                    title: Some(bare_title(&session.title, session.identifier.as_deref())),
                    at: None,
                    subtitle,
                    target: Some(WaitTarget { kind: "session".into(), id: session.id.clone() }),
                },
                state_rank(Some(session.state)),
                order,
                Some(session.state),
                since,
            )
        }
        "pr_checks" | "pr_closed" => {
            let Some(pr) = input.pull_requests.iter().find(|p| Some(p.id.as_str()) == subject) else {
                return done(
                    Face {
                        icon: icons.pull_request.clone(),
                        identifier: None,
                        title: Some(watch.label.clone()),
                        at: None,
                        subtitle: copy.pull_request.clone(),
                        target: None,
                    },
                    0,
                    order,
                    None,
                    None,
                );
            };
            let target = Some(WaitTarget { kind: "pr".into(), id: pr.id.clone() });
            let identifier = Some(format!("#{}", pr.number));
            let pr_text = |state: &str| match state {
                "draft" => (copy.pr.draft.clone(), icons.pr.draft.clone()),
                "merged" => (copy.pr.merged.clone(), icons.pr.merged.clone()),
                "closed" => (copy.pr.closed.clone(), icons.pr.closed.clone()),
                _ => (copy.pr.open.clone(), icons.pr.open.clone()),
            };
            if pr.state == "merged" || pr.state == "closed" {
                let (text, icon) = pr_text(&pr.state);
                return done(Face { icon, identifier, title: Some(pr.title.clone()), at: None, subtitle: text, target }, 0, order, None, None);
            }
            if watch.kind == "pr_checks" {
                let (text, icon) = match pr.checks.as_deref().unwrap_or("pending") {
                    "running" => (&copy.checks.running, &icons.checks.running),
                    "success" => (&copy.checks.success, &icons.checks.success),
                    "failure" => (&copy.checks.failure, &icons.checks.failure),
                    _ => (&copy.checks.pending, &icons.checks.pending),
                };
                return done(
                    Face {
                        icon: icon.clone(),
                        identifier,
                        title: Some(pr.title.clone()),
                        at: None,
                        subtitle: format!("{text} · {}", copy.wakes_on_checks),
                        target,
                    },
                    0,
                    order,
                    None,
                    None,
                );
            }
            let (text, icon) = pr_text(&pr.state);
            done(
                Face { icon, identifier, title: Some(pr.title.clone()), at: None, subtitle: format!("{text} · {}", copy.wakes_on_close), target },
                0,
                order,
                None,
                None,
            )
        }
        "issue_status" => {
            let wakes = match watch.status.as_deref().filter(|s| !s.is_empty()) {
                Some(status) => fill(&copy.wakes_on_status, &[("status", capitalize(status))]),
                None => copy.wakes_on_any_move.clone(),
            };
            let Some(issue) = input.issues.iter().find(|i| Some(i.id.as_str()) == subject) else {
                return done(
                    Face { icon: icons.issue.clone(), identifier: None, title: Some(watch.label.clone()), at: None, subtitle: wakes, target: None },
                    0,
                    order,
                    None,
                    None,
                );
            };
            done(
                Face {
                    icon: format!("status-{}", issue.category.replace('_', "-")),
                    identifier: Some(issue.identifier.clone()),
                    title: Some(issue.title.clone()),
                    at: None,
                    subtitle: format!("{} · {wakes}", issue.status),
                    target: Some(WaitTarget { kind: "issue".into(), id: issue.id.clone() }),
                },
                0,
                order,
                None,
                None,
            )
        }
        _ => {
            let at = ms(watch.at.as_deref());
            let subtitle = match at {
                Some(at) if at > input.now => fill(&copy.wakes_in, &[("duration", wait_duration(at - input.now))]),
                _ => copy.due.clone(),
            };
            done(
                Face { icon: icons.time.clone(), identifier: None, title: None, at: watch.at.clone(), subtitle, target: None },
                0,
                at.unwrap_or(0),
                None,
                None,
            )
        }
    }
}

/// The strip's name for a row: its identifier, else its title, else its subtitle (a time).
fn row_name(row: &WaitRow) -> String {
    row.identifier.clone().or_else(|| row.title.clone()).unwrap_or_else(|| row.subtitle.clone())
}

/// The strip's last resort: the row's whole line, else its subtitle (a time).
fn row_line(row: &WaitRow) -> String {
    let line = [row.identifier.as_deref(), row.title.as_deref()]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if line.is_empty() {
        row.subtitle.clone()
    } else {
        line
    }
}

/// THE view, or `None` when the session waits on nothing (no strip, the sheet closes).
pub fn waits_view(input: &WaitsInput) -> Option<WaitsView> {
    if input.watches.is_empty() {
        return None;
    }
    let (copy, rules) = (&WAITS.copy, WAITS.rules);
    let built: Vec<Built> = input.watches.iter().map(|watch| build(watch, input)).collect();
    let total = built.len();
    let mut by_kind: BTreeMap<WaitSectionKind, Vec<Built>> = BTreeMap::new();
    for entry in built {
        by_kind.entry(entry.section).or_default().push(entry);
    }
    for list in by_kind.values_mut() {
        list.sort_by(|a, b| a.rank.cmp(&b.rank).then(a.order.cmp(&b.order)).then(a.row.id.cmp(&b.row.id)));
    }
    let empty: Vec<Built> = Vec::new();
    let of = |kind: WaitSectionKind| by_kind.get(&kind).unwrap_or(&empty);

    // The strip (always over every watch, whatever the search).
    let caption = WaitSectionKind::ALL
        .into_iter()
        .filter(|kind| !of(*kind).is_empty())
        .map(|kind| plural(of(kind).len(), section_count(kind)))
        .collect::<Vec<_>>()
        .join(" · ");
    let sessions = of(WaitSectionKind::Sessions);
    let needs: Vec<&Built> = sessions.iter().filter(|e| e.state == Some(WaitSessionState::NeedsInput)).collect();
    let soon = of(WaitSectionKind::Times).iter().find(|entry| {
        ms(entry.row.at.as_deref()).is_some_and(|at| at > input.now && at - input.now <= rules.soon_minutes * MIN)
    });
    let working = sessions.iter().find(|e| e.state == Some(WaitSessionState::Working));
    let first = WaitSectionKind::ALL.into_iter().flat_map(|kind| of(kind).iter()).next()?;
    let title = if needs.len() == 1 {
        fill(&copy.strip.needs_one, &[("name", row_name(&needs[0].row))])
    } else if needs.len() > 1 {
        fill(&copy.strip.needs_many, &[("n", needs.len().to_string()), ("name", row_name(&needs[0].row))])
    } else if let Some(soon) = soon {
        soon.row.subtitle.clone()
    } else if let Some(working) = working {
        fill(&copy.strip.working, &[("name", row_name(&working.row))])
    } else {
        row_line(&first.row)
    };
    let strip = WaitStrip { caption, title, meta: (total > 1).then(|| total.to_string()) };

    // Idle ≥ rules.idleMinutes: the bulk stop.
    let idle: Vec<String> = sessions
        .iter()
        .filter(|e| e.state == Some(WaitSessionState::Idle) && e.since.is_some_and(|since| input.now - since >= rules.idle_minutes * MIN))
        .map(|e| e.row.id.clone())
        .collect();
    let folded = total > rules.fold_above;
    let query = if folded { input.query.as_deref().unwrap_or("").trim().to_lowercase() } else { String::new() };
    let expanded: HashSet<WaitSectionKind> = input.expanded.iter().copied().collect();
    let mut sections: Vec<WaitSection> = Vec::new();
    for kind in WaitSectionKind::ALL {
        let all: Vec<&Built> = of(kind).iter().filter(|e| query.is_empty() || e.search.contains(&query)).collect();
        if all.is_empty() {
            continue;
        }
        let limit = if folded && query.is_empty() && !expanded.contains(&kind) { rules.fold_rows } else { all.len() };
        let shown = limit.min(all.len());
        let more = all.len() - shown;
        sections.push(WaitSection {
            kind,
            title: section_title(kind).to_string(),
            count: all.len(),
            open: !folded || !query.is_empty() || sections.is_empty() || expanded.contains(&kind),
            rows: all[..shown].iter().map(|e| e.row.clone()).collect(),
            more,
            more_label: (more > 0).then(|| fill(&copy.show_more, &[("n", more.to_string())])),
            bulk: (folded && kind == WaitSectionKind::Sessions && !idle.is_empty())
                .then(|| WaitBulk { label: fill(&copy.bulk_folded, &[("n", idle.len().to_string())]), ids: idle.clone() }),
        });
    }
    let bulk = (!folded && !idle.is_empty()).then(|| WaitBulk { label: fill(&copy.bulk, &[("n", idle.len().to_string())]), ids: idle });
    Some(WaitsView { strip, total, folded, sections, bulk })
}

// ---------------------------------------------------------------------------
// The surface
// ---------------------------------------------------------------------------

/// [`waits_surface`]'s options.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct WaitsSurfaceOptions {
    /// The floating Assistant widget: compact rows, no meta.
    pub compact: bool,
    /// A time row's title by watch id: `at` in the viewer's local time.
    pub times: BTreeMap<String, String>,
    /// The search field's text (folded only).
    pub query: String,
}

/// The sheet body and its pinned footer (nested genUI nodes).
#[derive(Debug, Clone, PartialEq)]
pub struct WaitsSurface {
    pub body: Value,
    pub footer: Option<Value>,
}

fn node_id(prefix: &str, id: &str) -> String {
    let safe: String = id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    format!("{prefix}_{safe}")
}

fn event(name: &str, context: Option<Value>) -> Value {
    match context {
        Some(context) => json!({"event": {"name": name, "context": context}}),
        None => json!({"event": {"name": name}}),
    }
}

/// THE sheet as ONE genUI document (body + the pinned footer). Events:
/// `WAITS.events`.
pub fn waits_surface(view: &WaitsView, options: &WaitsSurfaceOptions) -> WaitsSurface {
    let (copy, icons, events) = (&WAITS.copy, &WAITS.icons, &WAITS.events);
    let row = |r: &WaitRow| -> Value {
        let items: Vec<Value> = r
            .menu
            .iter()
            .map(|item| json!({"label": item.label, "value": item.value, "icon": if item.value == "open" { &icons.open } else { &icons.stop }}))
            .collect();
        let title = r.title.clone().or_else(|| options.times.get(&r.id).cloned()).unwrap_or_else(|| r.subtitle.clone());
        let mut props = Map::new();
        props.insert("title".into(), json!(title));
        props.insert("subtitle".into(), json!(r.subtitle));
        props.insert("icon".into(), json!(r.icon));
        props.insert("chevron".into(), json!("none"));
        props.insert("pressable".into(), json!(r.target.is_some()));
        if let Some(identifier) = &r.identifier {
            props.insert("identifier".into(), json!(identifier));
        }
        if options.compact {
            props.insert("density".into(), json!("compact"));
        } else if let Some(meta) = &r.meta {
            props.insert("meta".into(), json!(meta));
        }
        let mut node = Map::new();
        node.insert("id".into(), json!(node_id("wait", &r.id)));
        node.insert("component".into(), json!("Row"));
        node.insert("props".into(), Value::Object(props));
        if r.target.is_some() {
            node.insert("on".into(), json!({"press": event(&events.open, Some(json!({"id": r.id})))}));
        }
        node.insert(
            "slots".into(),
            json!({"trailing": {
                "id": node_id("wait_menu", &r.id),
                "component": "Menu",
                "props": {"label": copy.more, "items": items},
                "on": {"select": event(&events.menu, Some(json!({"id": r.id})))},
                "children": [{"id": node_id("wait_more", &r.id), "component": "Button", "props": {"icon": icons.menu, "variant": "ghost", "size": "icon-xs", "label": copy.more}}],
            }}),
        );
        Value::Object(node)
    };
    let mut children: Vec<Value> = Vec::new();
    if view.folded {
        children.push(json!({
            "id": "waits_search",
            "component": "Input",
            "props": {
                "label": copy.search_label,
                "name": "waits_search",
                "type": "search",
                "variant": "box",
                "size": "sm",
                "placeholder": fill(&copy.search, &[("n", view.total.to_string())]),
                "value": options.query,
            },
            "on": {"change": event(&events.search, None)},
        }));
    }
    for section in &view.sections {
        let mut rows: Vec<Value> = section.rows.iter().map(row).collect();
        if let Some(label) = &section.more_label {
            rows.push(json!({
                "id": node_id("waits_show_more", section.kind.as_str()),
                "component": "Row",
                "props": {"title": label, "chevron": "none", "pressable": true, "density": "compact"},
                "on": {"press": event(&events.more, Some(json!({"kind": section.kind.as_str()})))},
            }));
        }
        let mut props = Map::new();
        props.insert("title".into(), json!(section.title));
        props.insert("count".into(), json!(section.count));
        if view.folded {
            props.insert("collapsible".into(), json!(true));
            props.insert("open".into(), json!(section.open));
        }
        if let Some(bulk) = &section.bulk {
            props.insert("actionLabel".into(), json!(bulk.label));
        }
        let mut node = Map::new();
        node.insert("id".into(), json!(node_id("waits_section", section.kind.as_str())));
        node.insert("component".into(), json!("Section"));
        node.insert("props".into(), Value::Object(props));
        if section.bulk.is_some() || view.folded {
            let mut on = Map::new();
            if section.bulk.is_some() {
                on.insert("action".into(), event(&events.bulk, None));
            }
            if view.folded {
                on.insert("change".into(), event(&events.toggle, Some(json!({"kind": section.kind.as_str()}))));
            }
            node.insert("on".into(), Value::Object(on));
        }
        node.insert("children".into(), Value::Array(rows));
        children.push(Value::Object(node));
    }
    if view.sections.is_empty() {
        children.push(json!({"id": "waits_empty", "component": "EmptyState", "props": {"icon": icons.no_match, "title": copy.no_match, "size": "list"}}));
    }
    let body = json!({
        "id": "waits",
        "component": "Stack",
        "props": {"direction": "vertical", "gap": if options.compact { "xs" } else { "sm" }},
        "children": children,
    });
    let footer = view.bulk.as_ref().map(|bulk| {
        json!({
            "id": "waits_footer",
            "component": "Stack",
            "props": {"direction": "horizontal", "justify": "end"},
            "children": [{"id": "waits_bulk", "component": "Button", "props": {"label": bulk.label, "icon": icons.stop, "variant": "ghost", "size": "sm"}, "on": {"press": event(&events.bulk, None)}}],
        })
    });
    WaitsSurface { body, footer }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(WAITS_JSON).unwrap()
    }

    #[test]
    fn spec_parses() {
        assert_eq!(WAITS.events.open, "waits_open");
    }

    #[test]
    fn views_match_the_fixture() {
        let fixture = fixture();
        for case in fixture["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let input: WaitsInput = serde_json::from_value(case["input"].clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
            let got = serde_json::to_value(waits_view(&input)).unwrap();
            assert_eq!(got, case["expected"], "{name}");
        }
    }

    #[test]
    fn surfaces_match_the_fixture() {
        let fixture = fixture();
        let cases = fixture["cases"].as_array().unwrap();
        for case in fixture["surfaceCases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let source = cases.iter().find(|c| c["name"] == case["case"]).unwrap_or_else(|| panic!("{name}: no case"));
            let input: WaitsInput = serde_json::from_value(source["input"].clone()).unwrap();
            let view = waits_view(&input).expect("a view");
            let options: WaitsSurfaceOptions = serde_json::from_value(case["options"].clone()).unwrap();
            let surface = waits_surface(&view, &options);
            let got = json!({"body": surface.body, "footer": surface.footer});
            assert_eq!(got, case["expected"], "{name}");
        }
    }
}
