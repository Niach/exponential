//! The hub's thresholds and its own lines, rendered from
//! `packages/eagent/fixtures/rules.json` (compiled in), like `copy.ts`.

use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::Value;

use crate::js;
use crate::model::Card;

const RULES_JSON: &str = include_str!("../../../../../packages/eagent/fixtures/rules.json");

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Caps {
    pub tree_max_depth: i64,
    pub tree_max_sessions: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reuse {
    pub max_ended_hours: i64,
    pub max_idle_hours: i64,
    pub max_children: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watchdog {
    pub unclaimed_minutes: i64,
    pub nudge_minutes: i64,
    pub undelivered_minutes: i64,
    pub resume_minutes: i64,
    pub offline_minutes: i64,
    pub stuck_minutes: i64,
    /// #EXP-2383: an unattended session idle with nothing left to wake it this long is told.
    pub dangling_minutes: i64,
    pub background_stuck_minutes: i64,
    pub online_window_seconds: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerRules {
    pub caught_up_after_minutes: i64,
}

/// #NEW-49: a session waits on at most `max_per_session` things (watched sessions + event watches).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchRules {
    pub max_per_session: usize,
}

#[derive(Debug, Deserialize)]
pub struct ReportRules {
    pub max: usize,
    pub fallback: String,
    /// #FEED-253: why a device ended a run itself (`endReason` -> copy).
    pub reasons: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskRules {
    pub plan_max: usize,
}

/// `rules.json`: the thresholds, the copy (kept as JSON, read by key) and the fixture defaults.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rules {
    pub caps: Caps,
    pub reuse: Reuse,
    pub watchdog: Watchdog,
    pub trigger: TriggerRules,
    pub watch: WatchRules,
    pub report: ReportRules,
    pub ask: AskRules,
    pub assistant_silent_events: Vec<String>,
    pub copy: Value,
    pub defaults: Value,
}

pub fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| serde_json::from_str(RULES_JSON).expect("packages/eagent/fixtures/rules.json parses"))
}

/// A copy line by its path under `copy`.
pub fn text(path: &[&str]) -> &'static str {
    let mut at = &rules().copy;
    for key in path {
        at = &at[*key];
    }
    at.as_str().unwrap_or_else(|| panic!("rules.json copy.{} is a string", path.join(".")))
}

/// `{name}` placeholders filled; an unknown name stays as written.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let word = after.len() - after.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_').len();
        if word > 0 && after[word..].starts_with('}') {
            let key = &after[..word];
            match values.iter().find(|(k, _)| *k == key) {
                Some((_, value)) => out.push_str(value),
                None => out.push_str(&rest[open..open + word + 2]),
            }
            rest = &after[word + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

pub fn blocked_text(window: Option<&str>, resets_at: Option<&str>) -> String {
    let window = window.filter(|w| !w.is_empty());
    let resets_at = resets_at.filter(|r| !r.is_empty());
    let window = window.map_or(String::new(), |w| fill(text(&["blockedDetail", "window"]), &[("window", w)]));
    let resets = match resets_at {
        Some(r) => format!(
            "{}{}",
            if window.is_empty() { " (" } else { ", " },
            fill(text(&["blockedDetail", "resets"]), &[("resetsAt", r)])
        ),
        None if !window.is_empty() => ")".into(),
        None => String::new(),
    };
    fill(text(&["blocked"]), &[("detail", &format!("{window}{resets}"))])
}

pub fn unclaimed_text() -> String {
    fill(text(&["unclaimed"]), &[("minutes", &rules().watchdog.unclaimed_minutes.to_string())])
}

pub fn undelivered_text() -> String {
    fill(text(&["undelivered"]), &[("minutes", &rules().watchdog.undelivered_minutes.to_string())])
}

pub fn stuck_text(minutes: i64) -> String {
    fill(text(&["stuck"]), &[("minutes", &minutes.to_string())])
}

pub fn unresumed_text() -> String {
    fill(text(&["unresumed"]), &[("minutes", &rules().watchdog.resume_minutes.to_string())])
}

pub fn offline_text() -> String {
    fill(text(&["offline"]), &[("minutes", &rules().watchdog.offline_minutes.to_string())])
}

/// #EXP-2383: an unattended session idle with nothing left to wake it: the line on itself.
pub fn dangling_text() -> String {
    fill(text(&["dangling"]), &[("minutes", &rules().watchdog.dangling_minutes.to_string())])
}

/// #EXP-2383: the same session still dangling after the turn that line caused: its listeners' line.
pub fn dangling_listeners_text() -> String {
    fill(text(&["danglingListeners"]), &[("minutes", &rules().watchdog.dangling_minutes.to_string())])
}

pub fn pr_opened_text(number: &str, url: &str) -> String {
    fill(text(&["prOpened"]), &[("number", number), ("url", url)])
}

pub fn too_many_watches_text() -> String {
    fill(text(&["tooManyWatches"]), &[("max", &rules().watch.max_per_session.to_string())])
}

/// #FEED-320: a time watch's line; `late` = its host was offline when it came due.
pub fn watch_at_text(label: &str, late: bool) -> String {
    fill(text(&[if late { "watchAtLate" } else { "watchAt" }]), &[("label", label)])
}

/// #FEED-319: input waiting on an offline host, said with the device's label.
pub fn offline_input_text(label: Option<&str>) -> String {
    let device = label.map(str::trim).filter(|l| !l.is_empty()).unwrap_or_else(|| text(&["offlineDevice"]));
    fill(text(&["offlineInput"]), &[("device", device)])
}

pub fn private_text(id: &str, lead: &str) -> String {
    fill(text(&["private"]), &[("lead", lead), ("id", id)])
}

/// Whole minutes since `alive` (None = NaN), never fewer than the stuck threshold (a skewed clock).
pub fn silent_minutes(alive: Option<i64>, now: i64) -> i64 {
    let minutes = alive.map_or(0, |alive| (now - alive).div_euclid(60_000));
    rules().watchdog.stuck_minutes.max(minutes)
}

fn clip(text: &str, max: usize) -> String {
    if js::len(text) > max {
        format!("{}…", js::trim_end(&js::slice(text, max - 1)))
    } else {
        text.to_string()
    }
}

/// What a listener's agent reads for a child's open question or plan
/// (`card` is a question; anything else renders as a plan).
pub fn ask_text(id: &str, card: &Card) -> String {
    let ask = |key: &str| text(&["askQuestion", key]);
    if let Card::Question { question, options, multi, custom } = card {
        let options: Vec<&str> = options.iter().flatten().filter_map(Value::as_str).collect();
        let flags: Vec<&str> = [
            (*multi == Some(true)).then(|| ask("several")),
            (*custom != Some(false)).then(|| ask("freeText")),
        ]
        .into_iter()
        .flatten()
        .collect();
        let flags = if flags.is_empty() { String::new() } else { format!(" ({})", flags.join(", ")) };
        let lines = [
            format!("{}{question}", text(&["askQuestionLead"])),
            if options.is_empty() { String::new() } else { fill(ask("options"), &[("options", &options.join(" | ")), ("flags", &flags)]) },
            fill(ask("answer"), &[("id", id)]),
        ];
        return lines.into_iter().filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n");
    }
    let (plan, questions) = match card {
        Card::Plan { plan, questions } => (plan.as_str(), questions.as_deref().unwrap_or_default()),
        _ => ("", &[][..]),
    };
    let questions: Vec<String> = questions
        .iter()
        .map(|q| {
            let labels: Vec<&str> = q.options.iter().map(|o| o.label.as_str()).collect();
            format!("- {}: {} ({})", q.id, q.prompt, labels.join(" | "))
        })
        .collect();
    let blocks = [
        text(&["askPlanLead"]).to_string(),
        clip(plan, rules().ask.plan_max),
        if questions.is_empty() { String::new() } else { format!("{}\n{}", ask("questions"), questions.join("\n")) },
        fill(ask("decide"), &[("id", id)]),
    ];
    blocks.into_iter().filter(|block| !block.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// The neutral ask line for a listener whose readers may not see the child.
pub fn ask_hidden_text(id: &str, card: &Card) -> String {
    let lead = if matches!(card, Card::Plan { .. }) { "askPrivatePlanLead" } else { "askPrivateQuestionLead" };
    fill(text(&["askHidden"]), &[("lead", text(&[lead])), ("id", id)])
}

pub fn schedule_text(cron: &str, tz: Option<&str>, caught_up: bool) -> String {
    let tz = tz.filter(|tz| !tz.is_empty()).map_or(String::new(), |tz| fill(text(&["scheduleTz"]), &[("tz", tz)]));
    fill(
        text(&["schedule"]),
        &[("cron", cron), ("tz", &tz), ("caughtUp", if caught_up { text(&["scheduleCaughtUp"]) } else { "" })],
    )
}

pub fn event_text(name: &str, emitted_by: &str, payload: &Value) -> String {
    let from = rules().copy["eventFrom"][emitted_by].as_str().unwrap_or_else(|| text(&["eventFrom", "server"]));
    fill(text(&["event"]), &[("name", name), ("from", from), ("payload", &js::stringify_pretty(payload))])
}

/// #EXP-2335: who ended a session, as its end lines name it (`session.end` data `endedBy`).
#[derive(Debug, Clone)]
pub enum EndActor {
    Person { name: String },
    Session { id: String, title: Option<String> },
}

impl EndActor {
    /// `{kind: "person", name}` or `{kind: "session", id, title?}`; anything else = no actor.
    pub fn from_value(value: Option<&Value>) -> Option<EndActor> {
        let value = value?;
        let field = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
        match value.get("kind").and_then(Value::as_str)? {
            "person" => Some(EndActor::Person { name: field("name").unwrap_or_default() }),
            "session" => Some(EndActor::Session { id: field("id")?, title: field("title") }),
            _ => None,
        }
    }
}

/// Why and by whom an End ended its rows (the session it named, the actor, the named summary; `summary_sealed` =
/// not the server's to quote).
#[derive(Debug, Clone)]
pub struct EndCause {
    pub top_id: String,
    pub actor: Option<EndActor>,
    pub summary: Option<String>,
    pub summary_sealed: bool,
}

const END_WHY_MAX: usize = 1000;

/// A session in an end line: its title quoted with its first 8 id characters, else those alone.
pub fn end_session_label(id: &str, title: Option<&str>) -> String {
    match title.map(js::trim).filter(|t| !t.is_empty()) {
        Some(name) => format!("\"{name}\" ({})", js::slice(id, 8)),
        None => js::slice(id, 8),
    }
}

pub fn end_actor_label(actor: Option<&EndActor>) -> String {
    match actor {
        None => text(&["endActorUnknown"]).to_string(),
        Some(EndActor::Session { id, title }) => end_session_label(id, title.as_deref()),
        Some(EndActor::Person { name }) => {
            let name = js::trim(name);
            if name.is_empty() {
                text(&["endActorUnknown"]).to_string()
            } else {
                name.to_string()
            }
        }
    }
}

fn end_why(cause: &EndCause) -> String {
    if cause.summary_sealed {
        return text(&["endWhySealed"]).to_string();
    }
    match cause.summary.as_deref().map(js::trim).filter(|s| !s.is_empty()) {
        Some(said) => format!("\"{}\"", clip(said, END_WHY_MAX)),
        None => text(&["endWhyNone"]).to_string(),
    }
}

/// #EXP-2335: the end line of a row an End ended without its own summary (the hub's rows carry no branch, so
/// `endWhere` never applies here).
pub fn end_line(row_id: &str, cause: &EndCause) -> String {
    let actor = end_actor_label(cause.actor.as_ref());
    if row_id == cause.top_id {
        let key = if matches!(cause.actor, Some(EndActor::Person { .. })) { "endByPerson" } else { "endNamedBare" };
        fill(text(&[key]), &[("actor", &actor)])
    } else {
        let top = end_session_label(&cause.top_id, None);
        fill(text(&["endCascade"]), &[("top", &top), ("actor", &actor), ("why", &end_why(cause))])
    }
}

/// #EXP-2335: the waking line of a row an End spared (`working` = it was mid-turn).
pub fn end_spared_text(working: bool, cause: &EndCause) -> String {
    let top = end_session_label(&cause.top_id, None);
    let actor = end_actor_label(cause.actor.as_ref());
    let key = if working { "endSpared" } else { "endSparedParent" };
    fill(text(&[key]), &[("top", &top), ("actor", &actor), ("why", &end_why(cause))])
}

/// #EXP-2437 (tree.json CONTINUATION): the line on the parent when someone other than the parent continues its ended
/// child as a new sibling (the hub's rows carry no titles).
pub fn continued_by_text(ended_id: &str, fresh_id: &str, actor: &EndActor) -> String {
    fill(
        text(&["continuedBy"]),
        &[
            ("ended", &end_session_label(ended_id, None)),
            ("actor", &end_actor_label(Some(actor))),
            ("fresh", &end_session_label(fresh_id, None)),
        ],
    )
}
