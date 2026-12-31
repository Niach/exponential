//! #EXP-1617 / #EXP-1804 — our own CI, the pure half ×4: THE CI RUN PAGE
//! (`packages/domain-contract/fixtures/ci-run.json`) and a device's CI
//! RUNNER SECTION (`fixtures/runner-settings.json`); TS reference
//! `packages/domain-contract/src/ci-run.ts`. The glyphs, tones and
//! durations are pr-checks' ([`crate::pr_checks`]). The copy is read off the
//! fixtures themselves (one source, never a Rust mirror to drift).

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::pr_checks::{check_duration_of, check_glyph, checks_first_text, format_check_duration, is_failing, CheckGlyph, CheckTone, ChecksFirst};
use crate::rows::{CiJobRow, CiRunRow, DeviceRow, RawJson};

runtime_fixture! { const CI_RUN_JSON = "ci-run.json"; }
runtime_fixture! { const RUNNER_SETTINGS_JSON = "runner-settings.json"; }

/// ci-run.json as parsed once.
pub static CI_RUN: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(CI_RUN_JSON).expect("ci-run.json parses"));
/// runner-settings.json as parsed once.
pub static RUNNER_SETTINGS: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(RUNNER_SETTINGS_JSON).expect("runner-settings.json parses"));

fn at<'a>(root: &'a Value, path: &str) -> &'a Value {
    path.split('.').fold(root, |value, key| &value[key])
}

fn text_at(root: &'static Value, path: &str) -> &'static str {
    at(root, path).as_str().unwrap_or_default()
}

/// ci-run.json `copy.<path>` (`tiles.status`, `reasons.needs`…).
pub fn copy(path: &str) -> &'static str {
    text_at(&CI_RUN["copy"], path)
}

/// ci-run.json `testIds.<key>`.
pub fn test_id(key: &str) -> &'static str {
    text_at(&CI_RUN["testIds"], key)
}

/// runner-settings.json `copy.<path>`.
pub fn runner_copy(path: &str) -> &'static str {
    text_at(&RUNNER_SETTINGS["copy"], path)
}

/// runner-settings.json `testIds.<key>`.
pub fn runner_test_id(key: &str) -> &'static str {
    text_at(&RUNNER_SETTINGS["testIds"], key)
}

/// `liveTailMs`: how often a running job's log is read again.
pub fn live_tail_ms() -> u64 {
    CI_RUN["liveTailMs"].as_u64().unwrap_or(2000)
}

/// #EXP-2439 `jobFilterAbove`: the jobs filter shows above this many jobs.
pub fn job_filter_above() -> usize {
    CI_RUN["jobFilterAbove"].as_u64().unwrap_or(8) as usize
}

/// `logMaxLines.wide` (the desktop is wide).
pub fn log_max_lines() -> u64 {
    CI_RUN["logMaxLines"]["wide"].as_u64().unwrap_or(32)
}

/// `copy.title` with the run's number.
pub fn run_title(number: i64) -> String {
    copy("title").replace("{number}", &number.to_string())
}

// ── the run page (ci-run.json) ───────────────────────────────────────────

/// The run's status for its first tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CiRunStatus {
    Queued,
    Running,
    Passed,
    Failed,
    Cancelled,
}

impl CiRunStatus {
    pub fn id(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn tone(self) -> CiTone {
        match self {
            Self::Queued | Self::Cancelled => CiTone::Neutral,
            Self::Running => CiTone::Info,
            Self::Passed => CiTone::Success,
            Self::Failed => CiTone::Danger,
        }
    }
}

/// A tile's tone (genUI `tone`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CiTone {
    Neutral,
    /// #EXP-2172: running, the one blue mark (ci-page.json `statusTones`).
    Info,
    Success,
    Danger,
}

impl CiTone {
    pub fn id(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Info => "info",
            Self::Success => "success",
            Self::Danger => "danger",
        }
    }
}

/// A red or cancelled job (#FEED-315: `cancelled` left the PR checks'
/// failing conclusions; a run's page still counts it here).
fn stopped(status: &str, conclusion: Option<&str>) -> bool {
    is_failing(status, conclusion) || (status == "completed" && conclusion == Some("cancelled"))
}

fn job_failing(job: &CiJobRow) -> bool {
    stopped(&job.status, job.conclusion.as_deref())
}

/// `runStatus`: queued = pending with nothing in progress, running = pending
/// with a job in progress; a finished run (#EXP-2724) = its stored
/// `conclusion` when set (success → passed, failure → failed, cancelled →
/// cancelled: its jobs may not be synced), else from the jobs: passed =
/// success, cancelled = a failure whose failing jobs are ALL cancelled,
/// failed = any other failure.
pub fn ci_run_status(state: &str, conclusion: Option<&str>, jobs: &[CiJobRow]) -> CiRunStatus {
    let jobs: Vec<(&str, Option<&str>)> = jobs.iter().map(|job| (job.status.as_str(), job.conclusion.as_deref())).collect();
    ci_run_status_of(state, conclusion, &jobs)
}

/// [`ci_run_status`] over `(status, conclusion)` pairs.
pub fn ci_run_status_of(state: &str, conclusion: Option<&str>, jobs: &[(&str, Option<&str>)]) -> CiRunStatus {
    match (state, conclusion) {
        ("pending", _) if jobs.iter().any(|(status, _)| *status == "in_progress") => CiRunStatus::Running,
        ("pending", _) => CiRunStatus::Queued,
        (_, Some("success")) => CiRunStatus::Passed,
        (_, Some("failure")) => CiRunStatus::Failed,
        (_, Some("cancelled")) => CiRunStatus::Cancelled,
        ("success", _) => CiRunStatus::Passed,
        _ => {
            let failing: Vec<&(&str, Option<&str>)> = jobs.iter().filter(|(status, conclusion)| stopped(status, *conclusion)).collect();
            if !failing.is_empty() && failing.iter().all(|(_, conclusion)| *conclusion == Some("cancelled")) {
                CiRunStatus::Cancelled
            } else {
                CiRunStatus::Failed
            }
        }
    }
}

fn ms_of(value: Option<&str>) -> Option<i64> {
    value.filter(|v| !v.is_empty()).and_then(crate::instant::parse_instant)
}

fn by_position(jobs: &[CiJobRow]) -> Vec<&CiJobRow> {
    let mut ordered: Vec<&CiJobRow> = jobs.iter().collect();
    ordered.sort_by_key(|job| job.position.unwrap_or(0));
    ordered
}

/// One job's `Row` (`jobRows`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CiJobListRow {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub glyph: CheckGlyph,
    pub tone: CheckTone,
    pub duration: Option<String>,
    /// #EXP-2172: the run page's status and its tone (`statusTones`).
    pub status: CiRunStatus,
    pub status_tone: CiTone,
}

/// `ciJobStatus`: a job's status in the run page's terms.
pub fn ci_job_status(status: &str, conclusion: Option<&str>) -> CiRunStatus {
    if status == "queued" {
        CiRunStatus::Queued
    } else if status != "completed" {
        CiRunStatus::Running
    } else if is_failing(status, conclusion) {
        CiRunStatus::Failed
    } else if conclusion == Some("success") {
        CiRunStatus::Passed
    } else {
        CiRunStatus::Cancelled
    }
}

fn reason_text(reason: Option<&str>) -> Option<String> {
    let reason = reason?;
    CI_RUN["copy"]["reasons"][reason].as_str().map(str::to_string)
}

/// `jobRows`: the jobs in planner order.
pub fn ci_job_rows(jobs: &[CiJobRow], now_ms: i64) -> Vec<CiJobListRow> {
    by_position(jobs)
        .into_iter()
        .map(|job| {
            let (glyph, tone) = check_glyph(&job.status, job.conclusion.as_deref());
            CiJobListRow {
                id: job.id.clone(),
                title: job.check.clone(),
                subtitle: if job.status == "completed" { reason_text(job.reason.as_deref()) } else { None },
                glyph,
                tone,
                duration: check_duration_of(&job.status, job.started_at.as_deref(), job.completed_at.as_deref(), now_ms),
                status: ci_job_status(&job.status, job.conclusion.as_deref()),
                status_tone: ci_job_status(&job.status, job.conclusion.as_deref()).tone(),
            }
        })
        .collect()
}

/// `jobsCaption`: `1 failed · 3 passed · 1 skipped` (the non-zero counts,
/// failed, running, queued, passed, cancelled).
pub fn ci_jobs_caption(jobs: &[(&str, Option<&str>)]) -> String {
    let order = [CiRunStatus::Failed, CiRunStatus::Running, CiRunStatus::Queued, CiRunStatus::Passed, CiRunStatus::Cancelled];
    order
        .iter()
        .filter_map(|status| {
            let count = jobs.iter().filter(|(s, c)| ci_job_status(s, *c) == *status).count();
            (count > 0).then(|| copy(&format!("jobsCaption.{}", status.id())).replace("{count}", &count.to_string()))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// `jobSummary`: the job Card's line, `Failed after 8m 25s on mint`.
pub fn ci_job_summary(job: &CiJobRow, runner_label: Option<&str>, now_ms: i64) -> String {
    let status = ci_job_status(&job.status, job.conclusion.as_deref());
    let duration = check_duration_of(&job.status, job.started_at.as_deref(), job.completed_at.as_deref(), now_ms);
    match status {
        CiRunStatus::Queued => copy("jobSummary.queued").to_string(),
        CiRunStatus::Cancelled => reason_text(job.reason.as_deref()).unwrap_or_else(|| copy("jobSummary.skipped").to_string()),
        _ => {
            let head = copy(&format!("jobSummary.{}", status.id())).replace("{duration}", duration.as_deref().unwrap_or(copy("none")));
            match runner_label.filter(|label| !label.is_empty()) {
                Some(runner) => format!("{head}{}", copy("jobSummary.on").replace("{runner}", runner)),
                None => head,
            }
        }
    }
}

/// One chip of the run page's strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CiRunChip {
    pub id: &'static str,
    pub label: String,
    pub icon: Option<&'static str>,
    pub dot: Option<&'static str>,
}

fn dot_of(tone: CiTone) -> &'static str {
    match tone {
        CiTone::Success => "$color.success",
        CiTone::Danger => "$color.destructive",
        CiTone::Info => "$color.info",
        CiTone::Neutral => "$color.mutedForeground",
    }
}

/// `chips`: status (dot) · First (#EXP-2994) · ref → base · sha · #PR · author · duration ·
/// runners (distinct labels in planner order); a chip without data is out.
pub fn ci_run_chips(
    run: &CiRunRow,
    jobs: &[CiJobRow],
    runner_label: &dyn Fn(&CiJobRow) -> Option<String>,
    pull_request: Option<(i64, &str)>,
    author: Option<&str>,
    first: Option<&ChecksFirst>,
    now_ms: i64,
) -> Vec<CiRunChip> {
    let status = ci_run_status(&run.state, run.conclusion.as_deref(), jobs);
    let mut chips = vec![CiRunChip { id: "status", label: copy(&format!("status.{}", status.id())).into(), icon: None, dot: Some(dot_of(status.tone())) }];
    if let Some(first) = first {
        chips.push(CiRunChip { id: "first", label: checks_first_text(first.by.as_deref()), icon: Some("arrow-up"), dot: None });
    }
    if let Some(r#ref) = run.r#ref.as_deref() {
        let label = match pull_request {
            Some((_, base)) => format!("{} → {}", r#ref, base),
            None => r#ref.to_string(),
        };
        chips.push(CiRunChip { id: "ref", label, icon: Some("git-branch"), dot: None });
    }
    chips.push(CiRunChip { id: "sha", label: run.sha.chars().take(7).collect(), icon: Some("hash"), dot: None });
    if let Some((number, _)) = pull_request {
        chips.push(CiRunChip { id: "pr", label: format!("#{number}"), icon: Some("git-pull-request"), dot: None });
    }
    if let Some(author) = author {
        chips.push(CiRunChip { id: "author", label: author.to_string(), icon: Some("user"), dot: None });
    }
    if let Some(started) = ms_of(run.started_at.as_deref()) {
        let end = ms_of(run.completed_at.as_deref()).unwrap_or(now_ms);
        chips.push(CiRunChip { id: "duration", label: format_check_duration(end - started), icon: Some("clock"), dot: None });
    }
    let mut runners: Vec<String> = Vec::new();
    for job in jobs {
        if let Some(label) = runner_label(job).filter(|label| !label.is_empty()) {
            if !runners.contains(&label) {
                runners.push(label);
            }
        }
    }
    if !runners.is_empty() {
        chips.push(CiRunChip { id: "runner", label: runners.join(", "), icon: Some("server"), dot: None });
    }
    chips
}

// ── #EXP-2997 THE DIAGNOSTIC OF A FAILED JOB ─────────────────────────────
// ci-run.json `diagnostics` holds the patterns; TS `ciFailureSummary`.

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiagnosticRuleSpec {
    pattern: String,
    file: Option<usize>,
    test: Option<usize>,
    message: Option<usize>,
    #[serde(default)]
    needs_marker: bool,
    #[serde(default)]
    next_line: bool,
    #[serde(default)]
    location: bool,
    #[serde(default)]
    closed: bool,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiagnosticsSpec {
    marker_reach: usize,
    location_reach: usize,
    closing_reach: usize,
    message_max: usize,
    message_lines: u64,
    file_head: String,
    location: String,
    closing: String,
    exit_code: String,
    markers: Vec<DiagnosticRuleSpec>,
    messages: Vec<DiagnosticRuleSpec>,
}

struct Diagnostics {
    spec: DiagnosticsSpec,
    file_head: Regex,
    location: Regex,
    closing: Regex,
    exit_code: Regex,
    markers: Vec<Regex>,
    messages: Vec<Regex>,
    stamp: Regex,
    ansi: Regex,
}

static DIAGNOSTICS: LazyLock<Diagnostics> = LazyLock::new(|| {
    let spec: DiagnosticsSpec = serde_json::from_value(CI_RUN["diagnostics"].clone()).expect("ci-run.json diagnostics");
    let regex = |pattern: &str| Regex::new(pattern).expect("a ci-run.json diagnostics pattern");
    Diagnostics {
        file_head: regex(&spec.file_head),
        location: regex(&spec.location),
        closing: regex(&spec.closing),
        exit_code: regex(&spec.exit_code),
        markers: spec.markers.iter().map(|rule| regex(&rule.pattern)).collect(),
        messages: spec.messages.iter().map(|rule| regex(&rule.pattern)).collect(),
        stamp: regex(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]+)?(?:Z|[+-][0-9]{2}:[0-9]{2}) "),
        ansi: regex(r"\x1b\[[0-?]*[ -/]*[@-~]"),
        spec,
    }
});

/// The most lines the diagnostic's message takes on the page.
pub fn failure_lines() -> u64 {
    DIAGNOSTICS.spec.message_lines
}

struct PlainLogLine<'a> {
    text: Cow<'a, str>,
    error: bool,
    /// The `##[group]` it is in.
    section: Option<usize>,
}

/// The log's content lines, numbered as LogView numbers them (index + 1:
/// the group markers get no number), escapes and timestamps removed; the
/// groups' titles.
fn plain_log_lines(text: &str) -> (Vec<PlainLogLine<'_>>, Vec<String>) {
    let mut lines = Vec::new();
    let mut titles: Vec<String> = Vec::new();
    let mut section = None;
    for raw in ci_log_lines(text) {
        let raw = match raw.as_bytes().first() {
            Some(first) if first.is_ascii_digit() => DIAGNOSTICS.stamp.find(raw).map_or(raw, |stamp| &raw[stamp.end()..]),
            _ => raw,
        };
        let line = if raw.contains('\u{1b}') { DIAGNOSTICS.ansi.replace_all(raw, "") } else { Cow::Borrowed(raw) };
        if let Some(title) = line.strip_prefix("##[group]") {
            section = Some(titles.len());
            titles.push(title.trim().to_string());
        } else if line.starts_with("##[endgroup]") {
            section = None;
        } else {
            let error = line.starts_with("##[error]");
            let blank = [' ', '\t', '\r'];
            let text = match line {
                Cow::Borrowed(line) => Cow::Borrowed(line.strip_prefix("##[error]").unwrap_or(line).trim_end_matches(blank)),
                Cow::Owned(line) => Cow::Owned(line.strip_prefix("##[error]").unwrap_or(&line).trim_end_matches(blank).to_string()),
            };
            lines.push(PlainLogLine { text, error, section });
        }
    }
    (lines, titles)
}

/// `failureSummary`: the failed job's title and message; the rest only with
/// a recognised diagnostic (`line` is some).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiFailureSummary {
    pub title: String,
    pub message: String,
    pub file: Option<String>,
    pub test: Option<String>,
    /// The message's line, numbered as LogView numbers it.
    pub line: Option<usize>,
    pub exit_code: Option<String>,
}

/// The first of `lines` a rule recognises, as (message, file, test, line);
/// None = none (never a guess).
fn find_diagnostic(lines: &[PlainLogLine]) -> Option<(String, Option<String>, Option<String>, usize)> {
    let rules = &*DIAGNOSTICS;
    let group = |hit: &regex::Captures, group: Option<usize>| group.and_then(|at| hit.get(at)).map(|text| text.as_str().to_string());
    let find = |pattern: &Regex, at: usize, reach: usize| {
        lines.iter().skip(at + 1).take(reach).find_map(|line| pattern.captures(&line.text).map(|hit| hit[1].to_string()))
    };
    let mut file_head: Option<String> = None;
    let mut marker: Option<(Option<String>, Option<String>, usize)> = None;
    for (at, line) in lines.iter().enumerate() {
        let text = line.text.as_ref();
        if text.is_empty() {
            continue;
        }
        if let Some(head) = rules.file_head.captures(text) {
            file_head = Some(head[1].to_string());
            continue;
        }
        if let Some((rule, hit)) = rules.spec.markers.iter().zip(&rules.markers).find_map(|(rule, pattern)| Some((rule, pattern.captures(text)?))) {
            marker = Some((group(&hit, rule.file).or_else(|| file_head.clone()), group(&hit, rule.test), at));
            continue;
        }
        for (rule, pattern) in rules.spec.messages.iter().zip(&rules.messages) {
            let Some(hit) = pattern.captures(text) else { continue };
            let near = marker.as_ref().filter(|(_, _, from)| at - from <= rules.spec.marker_reach);
            if rule.needs_marker && near.is_none() {
                continue;
            }
            let mut file = group(&hit, rule.file).or_else(|| near.and_then(|(file, _, _)| file.clone()));
            let mut test = near.and_then(|(_, test, _)| test.clone());
            let mut number = at;
            let mut message = group(&hit, rule.message);
            if rule.next_line {
                let Some(next) = (at + 1..lines.len()).find(|next| !lines[*next].text.is_empty()) else { continue };
                number = next;
                message = Some(lines[next].text.to_string());
            }
            if rule.location {
                let Some(found) = find(&rules.location, at, rules.spec.location_reach) else { continue };
                file = Some(found);
            }
            if rule.closed {
                let Some(found) = find(&rules.closing, at, rules.spec.closing_reach) else { continue };
                test = Some(found);
                file = file_head.clone();
            }
            let Some(message) = message else { continue };
            let message = message.trim();
            let shown = match message.char_indices().nth(rules.spec.message_max) {
                Some((cut, _)) => format!("{}…", &message[..cut]),
                None => message.to_string(),
            };
            return Some((shown, file, test, number));
        }
    }
    None
}

/// `failureSummary` (#EXP-2997): the first assertion or compiler diagnostic
/// of the step that failed (`{job} · {step}`, its file, test and LogView
/// line); without a recognised one `Failed in {job}` and the first error
/// line. None until an error line is read.
pub fn ci_failure_summary(check: Option<&str>, log: Option<&str>) -> Option<CiFailureSummary> {
    let (check, log) = (check?, log?);
    // Nearly every draw of a passing or running job ends here.
    if !log.contains("##[error]") {
        return None;
    }
    let (lines, titles) = plain_log_lines(log);
    let first = lines.iter().position(|line| line.error)?;
    // The step that failed: the lines of the first error's group up to it
    // (GitHub writes a step's output after its group: the lines since then).
    let section = lines[first].section;
    let from = lines[..first].iter().rposition(|line| line.section != section).map_or(0, |before| before + 1);
    let exit_code = lines[first..]
        .iter()
        .filter(|line| line.error)
        .find_map(|line| DIAGNOSTICS.exit_code.captures(&line.text))
        .map(|hit| hit[1].to_string());
    let failed_in = || copy("failure.title").replace("{job}", check);
    let Some((message, file, test, line)) = find_diagnostic(&lines[from..=first]) else {
        return Some(CiFailureSummary { title: failed_in(), message: lines[first].text.to_string(), exit_code, ..Default::default() });
    };
    let title = match section.map(|at| titles[at].as_str()).filter(|step| !step.is_empty()) {
        Some(step) => copy("failure.step").replacen("{step}", step, 1).replacen("{job}", check, 1),
        None => failed_in(),
    };
    Some(CiFailureSummary { title, message, file, test, line: Some(from + line + 1), exit_code })
}

/// `Go to line {line}` as LogView's `selection`. The same line again is
/// spelled `L6-L6`, so LogView sees a new selection and shows it again.
pub fn ci_line_anchor(line: i64, current: Option<&str>) -> String {
    let anchor = format!("L{line}");
    if current == Some(anchor.as_str()) { format!("{anchor}-{anchor}") } else { anchor }
}

/// `defaultJob`: the requested job when it is one of the run's, else the
/// first failing, else the first running, else the first.
pub fn ci_default_job(jobs: &[CiJobRow], requested: Option<&str>) -> Option<String> {
    let ordered = by_position(jobs);
    if let Some(requested) = requested.filter(|id| ordered.iter().any(|job| job.id == *id)) {
        return Some(requested.to_string());
    }
    ordered
        .iter()
        .find(|job| job_failing(job))
        .or_else(|| ordered.iter().find(|job| job.status == "in_progress"))
        .or_else(|| ordered.first())
        .map(|job| job.id.clone())
}

/// One step as the runner reports it (`ci_jobs.steps[]`, epoch ms).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CiStep {
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
}

/// A job's `steps` jsonb (tolerant: a malformed entry is skipped): the
/// synced row's text ([`RawJson`], #EXP-2445) or a structured value.
pub fn ci_steps_of<S: CiStepsSource + ?Sized>(steps: Option<&S>) -> Vec<CiStep> {
    steps.map(CiStepsSource::ci_steps).unwrap_or_default()
}

/// What [`ci_steps_of`] reads `steps` from.
pub trait CiStepsSource {
    fn ci_steps(&self) -> Vec<CiStep>;
}

impl CiStepsSource for RawJson {
    fn ci_steps(&self) -> Vec<CiStep> {
        steps_of_value(&self.value())
    }
}

impl CiStepsSource for Value {
    fn ci_steps(&self) -> Vec<CiStep> {
        steps_of_value(self)
    }
}

fn steps_of_value(steps: &Value) -> Vec<CiStep> {
    steps
        .as_array()
        .map(|steps| {
            steps
                .iter()
                .filter_map(|step| {
                    Some(CiStep {
                        name: step["name"].as_str()?.to_string(),
                        status: step["status"].as_str().unwrap_or("queued").to_string(),
                        conclusion: step["conclusion"].as_str().map(str::to_string),
                        started_at: step["startedAt"].as_i64(),
                        completed_at: step["completedAt"].as_i64(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A `TraceItem`'s status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CiTraceStatus {
    Pending,
    Running,
    Done,
    Skipped,
    Error,
}

impl CiTraceStatus {
    pub fn id(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Done => "done",
            Self::Skipped => "skipped",
            Self::Error => "error",
        }
    }
}

/// One step as a `TraceItem`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CiTraceItem {
    pub title: String,
    pub status: CiTraceStatus,
    pub description: Option<String>,
}

fn trace_status(step: &CiStep) -> CiTraceStatus {
    match (step.status.as_str(), step.conclusion.as_deref()) {
        ("queued", _) => CiTraceStatus::Pending,
        ("completed", Some("success")) => CiTraceStatus::Done,
        ("completed", Some("skipped" | "neutral")) => CiTraceStatus::Skipped,
        ("completed", _) => CiTraceStatus::Error,
        _ => CiTraceStatus::Running,
    }
}

/// `steps`: a job's steps as trace items, the description = the duration.
pub fn ci_steps(steps: &[CiStep], now_ms: i64) -> Vec<CiTraceItem> {
    steps
        .iter()
        .map(|step| {
            let end = match step.status.as_str() {
                "completed" => step.completed_at,
                "in_progress" => Some(now_ms),
                _ => None,
            };
            CiTraceItem {
                title: step.name.clone(),
                status: trace_status(step),
                description: match (step.started_at, end) {
                    (Some(started), Some(end)) => Some(format_check_duration(end - started)),
                    _ => None,
                },
            }
        })
        .collect()
}

/// The log as shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CiLogView {
    pub code: String,
    /// 1-based DISPLAYED lines of the runner's errors.
    pub highlight: Vec<usize>,
}

/// `logView`: the runner's markers become plain lines (`##[group]X` → `▸ X`,
/// `##[endgroup]` dropped, `##[error]X` → `Error: X` highlighted,
/// `##[warning]X` → `Warning: X`); a trailing newline adds no line.
pub fn ci_log_view(text: &str) -> CiLogView {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut highlight = Vec::new();
    for line in lines {
        if line.starts_with("##[endgroup]") {
            continue;
        }
        if let Some(rest) = line.strip_prefix("##[group]") {
            out.push(format!("▸ {rest}"));
        } else if let Some(rest) = line.strip_prefix("##[error]") {
            out.push(format!("Error: {rest}"));
            highlight.push(out.len());
        } else if let Some(rest) = line.strip_prefix("##[warning]") {
            out.push(format!("Warning: {rest}"));
        } else {
            out.push(line.to_string());
        }
    }
    CiLogView { code: out.join("\n"), highlight }
}

/// THE one default action of the run page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CiPrimary {
    RerunFailed,
    RerunAll,
    Cancel,
}

impl CiPrimary {
    pub fn id(self) -> &'static str {
        match self {
            Self::RerunFailed => "rerunFailed",
            Self::RerunAll => "rerunAll",
            Self::Cancel => "cancel",
        }
    }
}

/// What the run offers (#EXP-2172 redesign).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CiRunActions {
    /// Cancel while pending, Re-run failed after a failure, else Re-run all;
    /// None when the run is not ours to change (GitHub without write).
    pub primary: Option<CiPrimary>,
    /// The ⋯ menu: `runFirst` | `stopFirst` (#EXP-2994), `rerunAll` (when
    /// not the primary), `openExternal`.
    pub menu: Vec<&'static str>,
}

/// `actions`. `first` (#EXP-2994) = whether its pull request goes first, for
/// a team owner; None = nobody may change that here.
pub fn ci_run_actions(run: &CiRunRow, first: Option<bool>) -> CiRunActions {
    let github = run.provider.as_deref() == Some("github");
    let writable = !github || run.external_access.as_deref() == Some("write");
    let primary = writable.then(|| match run.state.as_str() {
        "pending" => CiPrimary::Cancel,
        "failure" => CiPrimary::RerunFailed,
        _ => CiPrimary::RerunAll,
    });
    let mut menu = Vec::new();
    if let Some(first) = first.filter(|_| !github) {
        menu.push(if first { "stopFirst" } else { "runFirst" });
    }
    if writable && primary != Some(CiPrimary::RerunAll) {
        menu.push("rerunAll");
    }
    if github && run.external_url.as_deref().is_some_and(|url| !url.is_empty()) {
        menu.push("openExternal");
    }
    CiRunActions { primary, menu }
}

/// The run page's link (`details_url`): `/t/<team>/ci/<runId>[?job=<jobId>]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CiRunLink {
    pub team_slug: String,
    pub run_id: String,
    pub job_id: Option<String>,
}

/// Parses an instance PATH (query and hash kept, as `AppLink::App` holds
/// it) into the run page's link; `None` = another page.
pub fn ci_run_link(path: &str) -> Option<CiRunLink> {
    let path = path.split('#').next().unwrap_or_default();
    let (path, query) = match path.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (path, None),
    };
    let segments: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    let ["", "t", team_slug, "ci", run_id] = segments.as_slice() else {
        return None;
    };
    if team_slug.is_empty() || run_id.is_empty() {
        return None;
    }
    let job_id = query.and_then(|query| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, value)| *key == "job" && !value.is_empty())
            .map(|(_, value)| value.to_string())
    });
    Some(CiRunLink { team_slug: team_slug.to_string(), run_id: run_id.to_string(), job_id })
}

// ── the runner section (runner-settings.json) ────────────────────────────

/// `devices.runner` (`defaults` fill a NULL one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerSettings {
    pub enabled: bool,
    pub labels: Vec<String>,
    pub slots: u32,
    pub timeout_min: u32,
    /// #EXP-2193: the job's memory cap (MB) and pause-while-a-game-runs.
    pub memory_max_mb: u32,
    pub pause_when_busy: bool,
}

/// The row's `runner` jsonb, the fixture's `defaults` for NULL or a missing
/// key.
pub fn runner_settings(runner: Option<&Value>) -> RunnerSettings {
    let defaults = &RUNNER_SETTINGS["defaults"];
    let pick = |key: &str| runner.and_then(|runner| runner.get(key)).filter(|value| !value.is_null()).unwrap_or(&defaults[key]);
    RunnerSettings {
        enabled: pick("enabled").as_bool().unwrap_or(false),
        labels: pick("labels")
            .as_array()
            .map(|labels| labels.iter().filter_map(|label| label.as_str().map(str::to_string)).collect())
            .unwrap_or_default(),
        slots: pick("slots").as_u64().unwrap_or(1) as u32,
        timeout_min: pick("timeoutMin").as_u64().unwrap_or(60) as u32,
        memory_max_mb: pick("memoryMaxMb").as_u64().unwrap_or(8192) as u32,
        pause_when_busy: pick("pauseWhenBusy").as_bool().unwrap_or(true),
    }
}

/// `limits.labels`.
pub fn runner_max_labels() -> usize {
    RUNNER_SETTINGS["limits"]["labels"].as_u64().unwrap_or(16) as usize
}

/// `limits.slots` (min, max).
pub fn runner_slot_limits() -> (u32, u32) {
    let slots = &RUNNER_SETTINGS["limits"]["slots"];
    (slots["min"].as_u64().unwrap_or(1) as u32, slots["max"].as_u64().unwrap_or(16) as u32)
}

/// `timeoutOptions` as (value, label).
pub fn runner_timeout_options() -> Vec<(String, String)> {
    runner_options("timeoutOptions")
}

/// `memoryOptions` as (value, label) (#EXP-2193).
pub fn runner_memory_options() -> Vec<(String, String)> {
    runner_options("memoryOptions")
}

fn runner_options(key: &str) -> Vec<(String, String)> {
    RUNNER_SETTINGS[key]
        .as_array()
        .map(|options| {
            options
                .iter()
                .map(|option| {
                    (
                        option["value"].as_str().unwrap_or_default().to_string(),
                        option["label"].as_str().unwrap_or_default().to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `normalizeLabel`: trimmed, lowercased, then eCode's label rule
/// `^[a-z0-9][a-z0-9._-]{0,31}$`; `None` = refused.
pub fn normalize_runner_label(input: &str) -> Option<String> {
    let label = input.trim().to_lowercase();
    let mut chars = label.chars();
    let first = chars.next()?;
    let ok = (first.is_ascii_lowercase() || first.is_ascii_digit())
        && label.chars().count() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    ok.then_some(label)
}

/// The section's notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunnerNotice {
    Unsupported,
    Phone,
    Update,
}

impl RunnerNotice {
    pub fn id(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::Phone => "phone",
            Self::Update => "update",
        }
    }
}

/// `unsupported` (#EXP-2193): the desktop app on macOS or Windows gets no
/// runner yet (a job could read the app's data); a server daemon keeps it.
pub fn runner_unsupported(kind: Option<&str>, platform: Option<&str>) -> bool {
    kind == Some("desktop") && matches!(platform, Some("macos" | "darwin" | "windows"))
}

/// `notice`: an unsupported desktop, a phone client never runs jobs, a
/// device without the `ci-runner` cap is too old to.
pub fn runner_notice(client: &str, caps: &[String], kind: Option<&str>, platform: Option<&str>) -> Option<RunnerNotice> {
    if runner_unsupported(kind, platform) {
        Some(RunnerNotice::Unsupported)
    } else if matches!(client, "ios" | "android" | "web-mobile") {
        Some(RunnerNotice::Phone)
    } else if !caps.iter().any(|cap| cap == "ci-runner") {
        Some(RunnerNotice::Update)
    } else {
        None
    }
}

/// #EXP-2175 (`onboarding`): one runner switch of the device-setup block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerOnboardingRow {
    /// The device ROW's id.
    pub device_id: String,
    /// The device's label.
    pub title: String,
    /// `unsupported` or `update` (never `phone`).
    pub notice: Option<RunnerNotice>,
    pub checked: bool,
    /// A notice while off.
    pub disabled: bool,
}

/// `onboarding.label`.
pub fn runner_onboarding_label() -> &'static str {
    text_at(&RUNNER_SETTINGS["onboarding"], "label")
}

/// `runnerOnboardingRows`: one row per desktop or server device, in order.
pub fn runner_onboarding_rows(devices: &[DeviceRow]) -> Vec<RunnerOnboardingRow> {
    devices
        .iter()
        .filter(|device| matches!(device.kind.as_deref(), Some("desktop" | "server")))
        .map(|device| {
            let notice = if runner_unsupported(device.kind.as_deref(), device.platform.as_deref()) {
                Some(RunnerNotice::Unsupported)
            } else if device.cap_ids().iter().any(|cap| cap == "ci-runner") {
                None
            } else {
                Some(RunnerNotice::Update)
            };
            let checked = device.runner.as_ref().and_then(|runner| runner.get("enabled")).and_then(Value::as_bool) == Some(true);
            RunnerOnboardingRow {
                device_id: device.id.clone(),
                title: device.label.clone().unwrap_or_default(),
                notice,
                checked,
                disabled: notice.is_some() && !checked,
            }
        })
        .collect()
}

/// `osLabel`: the OS label a runner always has.
pub fn runner_os_label(platform: Option<&str>) -> Option<&'static str> {
    match platform? {
        "linux" => Some("linux"),
        "macos" | "darwin" => Some("mac"),
        "windows" => Some("windows"),
        _ => None,
    }
}

// ── #EXP-2665 THE JOB GRAPH AND THE LOG VIEW ─────────────────────────────
// Danny 2026-12-09 ("detail view ... just like in github"): the run page
// draws its jobs as the catalogue's JobGraph (stages by `needs`) and the
// selected job's log as ONE LogView whose folding sections are the steps.

/// One JobGraph job (`ciJobGraph`); `status` = the catalogue's `ciStatus`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct CiGraphJob {
    pub id: String,
    pub name: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,
    pub needs: Vec<String>,
}

/// A job's `needs` keys (the synced jsonb text, tolerant).
pub fn ci_job_needs(job: &CiJobRow) -> Vec<String> {
    job.needs
        .as_ref()
        .map(RawJson::value)
        .and_then(|value| value.as_array().map(|keys| keys.iter().filter_map(|key| key.as_str().map(str::to_string)).collect()))
        .unwrap_or_default()
}

/// ci-run.json `jobGraphCases`: the run's jobs as JobGraph jobs, planner
/// order; `needs` = the ids of the jobs whose keys it names (unknown keys
/// dropped); a planned skip is `skipped`, a cancel `cancelled`.
pub fn ci_job_graph(jobs: &[CiJobRow], now_ms: i64) -> Vec<CiGraphJob> {
    let mut by_key: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
    for job in jobs {
        if let Some(key) = job.key.as_deref().filter(|key| !key.is_empty()) {
            by_key.entry(key).or_default().push(job.id.as_str());
        }
    }
    let rows: std::collections::HashMap<String, CiJobListRow> = ci_job_rows(jobs, now_ms).into_iter().map(|row| (row.id.clone(), row)).collect();
    by_position(jobs)
        .into_iter()
        .map(|job| {
            let base = ci_job_status(&job.status, job.conclusion.as_deref());
            let status = if base == CiRunStatus::Cancelled && job.conclusion.as_deref() == Some("skipped") { "skipped" } else { base.id() };
            let needs = ci_job_needs(job)
                .iter()
                .flat_map(|key| by_key.get(key.as_str()).cloned().unwrap_or_default())
                .filter(|id| *id != job.id)
                .map(str::to_string)
                .collect();
            CiGraphJob { id: job.id.clone(), name: job.check.clone(), status, duration: rows.get(&job.id).and_then(|row| row.duration.clone()), needs }
        })
        .collect()
}

/// The log's lines as LogView takes them (a trailing newline adds none).
pub fn ci_log_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

/// One LogView section (`ciLogSections`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct CiLogSection {
    pub status: &'static str,
    pub duration: Option<String>,
}

fn step_status(status: CiTraceStatus) -> &'static str {
    match status {
        CiTraceStatus::Pending => "queued",
        CiTraceStatus::Running => "running",
        CiTraceStatus::Done => "passed",
        CiTraceStatus::Skipped => "skipped",
        CiTraceStatus::Error => "failed",
    }
}

/// ci-run.json `logSectionsCases`: one `{status, duration}` per `##[group]`
/// of the log, in order: the step of that name (else the step whose name
/// starts the title, `Checkout 8f3c2a9`); a group without a step is
/// `failed` when it holds an `##[error]` line, `running` when it is the
/// last group of a job still running, else `passed`.
pub fn ci_log_sections(text: &str, steps: &[CiStep], job_running: bool, now_ms: i64) -> Vec<CiLogSection> {
    let items = ci_steps(steps, now_ms);
    let mut groups: Vec<(&str, bool)> = Vec::new();
    for line in ci_log_lines(text) {
        if let Some(title) = line.strip_prefix("##[group]") {
            groups.push((title.trim(), false));
        } else if line.starts_with("##[error]") {
            if let Some(last) = groups.last_mut() {
                last.1 = true;
            }
        }
    }
    let mut used = vec![false; items.len()];
    let count = groups.len();
    groups
        .into_iter()
        .enumerate()
        .map(|(i, (title, error))| {
            let found = items
                .iter()
                .enumerate()
                .position(|(k, item)| !used[k] && item.title == title)
                .or_else(|| items.iter().enumerate().position(|(k, item)| !used[k] && title.starts_with(&format!("{} ", item.title))));
            if let Some(at) = found {
                used[at] = true;
                return CiLogSection { status: step_status(items[at].status), duration: items[at].description.clone() };
            }
            let status = if error {
                "failed"
            } else if job_running && i + 1 == count {
                "running"
            } else {
                "passed"
            };
            CiLogSection { status, duration: None }
        })
        .collect()
}

// ── #EXP-2724: a finished run's jobs read on demand (`ci.runJobs`) ──────

/// `ci.runJobs`' camelCase rows as synced rows (unreadable ones dropped).
pub fn wire_jobs(jobs: &[Value]) -> Vec<CiJobRow> {
    fn snake(key: &str) -> String {
        let mut out = String::with_capacity(key.len() + 4);
        for c in key.chars() {
            if c.is_ascii_uppercase() {
                out.push('_');
                out.push(c.to_ascii_lowercase());
            } else {
                out.push(c);
            }
        }
        out
    }
    jobs.iter()
        .filter_map(|job| {
            let object: serde_json::Map<String, Value> = job.as_object()?.iter().map(|(k, v)| (snake(k), v.clone())).collect();
            serde_json::from_value(Value::Object(object)).ok()
        })
        .collect()
}

/// ci-run.json DATA: the run page's jobs = the synced rows plus the ones
/// read on demand that are not synced (a synced row wins: it is live).
pub fn union_jobs(synced: Vec<CiJobRow>, read: &[CiJobRow]) -> Vec<CiJobRow> {
    if read.is_empty() {
        return synced;
    }
    let have: std::collections::HashSet<String> = synced.iter().map(|job| job.id.clone()).collect();
    let mut out = synced;
    out.extend(read.iter().filter(|job| !have.contains(&job.id)).cloned());
    out
}

// ── the fixtures as rows (the specimens ×4 draw from them) ───────────────

/// The fixture's camelCase jobs as synced rows (`runnerLabel` rides in
/// `runner_device_id`: the specimens name runners by label; a missing
/// `position` = the index).
pub fn fixture_jobs(jobs: &Value) -> Vec<CiJobRow> {
    jobs.as_array()
        .map(|jobs| {
            jobs.iter()
                .enumerate()
                .map(|(index, job)| {
                    let text = |key: &str| job[key].as_str().map(str::to_string);
                    CiJobRow {
                        id: text("id").unwrap_or_else(|| format!("job-{index}")),
                        team_id: None,
                        run_id: String::new(),
                        key: text("key"),
                        check: text("check").unwrap_or_default(),
                        position: Some(job["position"].as_i64().unwrap_or(index as i64)),
                        runs_on: None,
                        needs: job.get("needs").filter(|needs| !needs.is_null()).map(RawJson::from_value),
                        matrix: None,
                        timeout_min: None,
                        status: text("status").unwrap_or_default(),
                        conclusion: text("conclusion"),
                        reason: text("reason"),
                        runner_device_id: text("runnerLabel"),
                        steps: job.get("steps").map(RawJson::from_value),
                        log_key: None,
                        log_bytes: None,
                        queued_at: None,
                        started_at: text("startedAt"),
                        completed_at: text("completedAt"),
                        provider: text("provider"),
                        external_id: None,
                        external_url: None,
                        held_by: text("heldBy"),
                        held_reason: text("heldReason"),
                        created_at: None,
                        updated_at: None,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The fixture's camelCase run as a synced row.
pub fn fixture_run(run: &Value) -> CiRunRow {
    let text = |key: &str| run[key].as_str().map(str::to_string);
    CiRunRow {
        id: text("id").unwrap_or_default(),
        team_id: None,
        repository_id: text("repositoryId"),
        number: run["number"].as_i64(),
        name: text("name").unwrap_or_default(),
        sha: text("sha").unwrap_or_default(),
        r#ref: text("ref"),
        trigger: text("trigger"),
        pull_request_id: text("pullRequestId"),
        state: text("state").unwrap_or_default(),
        error: text("error"),
        rerun_of: None,
        created_by_user_id: text("createdByUserId"),
        started_at: text("startedAt"),
        completed_at: text("completedAt"),
        provider: text("provider"),
        title: text("title"),
        external_id: None,
        external_url: text("externalUrl"),
        external_attempt: None,
        external_access: text("externalAccess"),
        merge_train_id: text("mergeTrainId"),
        conclusion: text("conclusion"),
        created_at: text("createdAt"),
        updated_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/ci-run.json");
    const RUNNER: &str = include_str!("../../../../../packages/domain-contract/fixtures/runner-settings.json");

    fn fixture() -> Value {
        serde_json::from_str(FIXTURE).expect("ci-run.json parses")
    }

    fn runner() -> Value {
        serde_json::from_str(RUNNER).expect("runner-settings.json parses")
    }

    fn now(case: &Value) -> i64 {
        crate::instant::parse_instant(case["now"].as_str().unwrap()).unwrap()
    }

    fn row_json(row: &CiJobListRow) -> Value {
        json!({
            "id": row.id,
            "title": row.title,
            "subtitle": row.subtitle,
            "glyph": row.glyph.concept(),
            "tone": row.tone.id(),
            "duration": row.duration,
        })
    }

    #[test]
    fn read_jobs_join_the_synced_ones() {
        let read = wire_jobs(&[
            json!({"id": "a", "runId": "r", "check": "build", "position": 0, "status": "completed", "conclusion": "success", "steps": [], "needs": [], "matrix": {}, "runsOn": ["linux"], "queuedAt": "2026-11-01T00:00:00.000Z"}),
            json!({"id": "b", "runId": "r", "check": "test", "position": 1, "status": "completed", "conclusion": "cancelled", "steps": [], "needs": ["a"], "matrix": {}, "runsOn": []}),
            json!("not a row"),
        ]);
        assert_eq!(read.iter().map(|job| (job.id.as_str(), job.check.as_str(), job.position)).collect::<Vec<_>>(), vec![("a", "build", Some(0)), ("b", "test", Some(1))]);
        let mut live = read[0].clone();
        live.status = "in_progress".into();
        let jobs = union_jobs(vec![live], &read);
        assert_eq!(jobs.iter().map(|job| (job.id.as_str(), job.status.as_str())).collect::<Vec<_>>(), vec![("a", "in_progress"), ("b", "completed")]);
    }

    #[test]
    fn run_status_matches_the_fixture() {
        for case in fixture()["runStatus"].as_array().unwrap() {
            let status = ci_run_status(case["state"].as_str().unwrap(), case["conclusion"].as_str(), &fixture_jobs(&case["jobs"]));
            assert_eq!(json!({"status": status.id(), "tone": status.tone().id()}), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn job_rows_match_the_fixture() {
        for case in fixture()["jobRows"].as_array().unwrap() {
            let got: Vec<Value> = ci_job_rows(&fixture_jobs(&case["jobs"]), now(case))
                .iter()
                .map(|row| {
                    let mut value = row_json(row);
                    value["status"] = json!(row.status.id());
                    value["statusTone"] = json!(row.status_tone.id());
                    value
                })
                .collect();
            assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn default_job_matches_the_fixture() {
        for case in fixture()["defaultJob"].as_array().unwrap() {
            let got = ci_default_job(&fixture_jobs(&case["jobs"]), case["requested"].as_str());
            assert_eq!(got.map(Value::String).unwrap_or(Value::Null), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn steps_match_the_fixture() {
        for case in fixture()["steps"].as_array().unwrap() {
            let got: Vec<Value> = ci_steps(&ci_steps_of(Some(&case["steps"])), now(case))
                .iter()
                .map(|item| json!({"title": item.title, "status": item.status.id(), "description": item.description}))
                .collect();
            assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
        }
    }

    /// #EXP-2445: a synced row keeps `steps` (and `needs`, `matrix`) as the
    /// store's JSON text and reads the same steps out of it;
    /// unknown step fields ride along, a non-container string stays a string.
    #[test]
    fn a_synced_job_reads_its_steps_from_the_stored_text() {
        for case in fixture()["steps"].as_array().unwrap() {
            let mut steps = case["steps"].clone();
            if let Some(first) = steps.as_array_mut().and_then(|steps| steps.first_mut()) {
                first["someFutureField"] = json!({"nested": [1, 2]});
            }
            let stored = json!({
                "id": "j1", "run_id": "r1", "check": "test", "status": "queued",
                "steps": serde_json::to_string(&steps).unwrap(),
                "runs_on": "[\"linux\", \"x64\"]", "needs": "[]", "matrix": "not json",
            });
            let row: CiJobRow = serde_json::from_value(stored).unwrap();
            assert_eq!(ci_steps_of(row.steps.as_ref()), ci_steps_of(Some(&case["steps"])), "{}", case["name"]);
            assert_eq!(row.runs_on, Some(json!(["linux", "x64"])));
            assert_eq!(row.needs.as_ref().map(RawJson::value), Some(json!([])));
            assert_eq!(row.matrix.as_ref().map(RawJson::value), Some(json!("not json")));
        }
        let wire: CiJobRow = serde_json::from_value(json!({"id": "j2", "steps": [{"name": "a", "status": "completed"}], "needs": null})).unwrap();
        assert_eq!(ci_steps_of(wire.steps.as_ref()).len(), 1);
        assert_eq!(wire.needs, None);
    }

    #[test]
    fn log_view_matches_the_fixture() {
        for case in fixture()["logView"].as_array().unwrap() {
            let view = ci_log_view(case["text"].as_str().unwrap());
            assert_eq!(json!({"code": view.code, "highlight": view.highlight}), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn actions_match_the_fixture() {
        for case in fixture()["actions"].as_array().unwrap() {
            let actions = ci_run_actions(&fixture_run(case), case["first"].as_bool());
            let got = json!({"primary": actions.primary.map(CiPrimary::id), "menu": actions.menu});
            assert_eq!(got, case["expected"], "{}", case["name"]);
        }
    }

    fn pairs(jobs: &[CiJobRow]) -> Vec<(&str, Option<&str>)> {
        jobs.iter().map(|job| (job.status.as_str(), job.conclusion.as_deref())).collect()
    }

    #[test]
    fn jobs_caption_matches_the_fixture() {
        for case in fixture()["jobsCaption"].as_array().unwrap() {
            let jobs = fixture_jobs(&case["jobs"]);
            assert_eq!(ci_jobs_caption(&pairs(&jobs)), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn job_summary_matches_the_fixture() {
        for case in fixture()["jobSummary"].as_array().unwrap() {
            let job = &fixture_jobs(&json!([case["job"]]))[0];
            let got = ci_job_summary(job, job.runner_device_id.as_deref(), now(case));
            assert_eq!(got, case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn chips_match_the_fixture() {
        for case in fixture()["chips"].as_array().unwrap() {
            let pr = case["pullRequest"].as_object().map(|pr| (pr["number"].as_i64().unwrap(), pr["base"].as_str().unwrap()));
            let chips = ci_run_chips(&fixture_run(&case["run"]), &fixture_jobs(&case["jobs"]), &|job| job.runner_device_id.clone(), pr, case["author"].as_str(), serde_json::from_value::<Option<ChecksFirst>>(case["first"].clone()).unwrap().as_ref(), now(case));
            let got: Vec<Value> = chips.iter().map(|chip| json!({"id": chip.id, "label": chip.label, "icon": chip.icon, "dot": chip.dot})).collect();
            assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn failure_summary_matches_the_fixture() {
        for case in fixture()["failureSummary"].as_array().unwrap() {
            let got = ci_failure_summary(case["job"]["check"].as_str(), case["log"].as_str());
            let got = got.map(|summary| serde_json::to_value(summary).unwrap()).unwrap_or(Value::Null);
            assert_eq!(got, case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn the_same_line_again_is_a_new_selection() {
        assert_eq!(ci_line_anchor(6, None), "L6");
        assert_eq!(ci_line_anchor(6, Some("L6")), "L6-L6");
        assert_eq!(ci_line_anchor(6, Some("L6-L6")), "L6");
        assert_eq!(ci_line_anchor(6, Some("L2")), "L6");
    }

    #[test]
    fn the_specimen_selects_its_failing_job() {
        let fixture = fixture();
        let specimen = &fixture["specimen"];
        assert_eq!(ci_default_job(&fixture_jobs(&specimen["jobs"]), None).as_deref(), specimen["selected"].as_str());
        assert_eq!(ci_log_view(specimen["log"].as_str().unwrap()).highlight.len(), 1);
    }

    #[test]
    fn the_copy_reads_off_the_fixture() {
        assert_eq!(run_title(12), "Run #12");
        assert_eq!(test_id("log"), "ci-run-log");
        assert_eq!(live_tail_ms(), 2000);
        assert_eq!(log_max_lines(), 32);
        assert_eq!(runner_copy("section"), "CI runner");
        assert_eq!(runner_test_id("switch"), "runner-enabled");
        assert_eq!(runner_timeout_options()[2], ("60".to_string(), "1 h".to_string()));
        assert_eq!(runner_slot_limits(), (1, 16));
        assert_eq!(runner_max_labels(), 16);
    }

    #[test]
    fn the_run_link_parses() {
        assert_eq!(
            ci_run_link("/t/acme/ci/r12?job=j2"),
            Some(CiRunLink { team_slug: "acme".into(), run_id: "r12".into(), job_id: Some("j2".into()) })
        );
        assert_eq!(ci_run_link("/t/acme/ci/r12/").map(|link| link.job_id), Some(None));
        assert_eq!(ci_run_link("/t/acme/boards/x"), None);
        assert_eq!(ci_run_link("/t/acme/ci"), None);
    }

    #[test]
    fn normalize_label_matches_the_fixture() {
        for case in runner()["normalizeLabel"].as_array().unwrap() {
            let got = normalize_runner_label(case["input"].as_str().unwrap());
            assert_eq!(got.map(Value::String).unwrap_or(Value::Null), case["expected"], "{}", case["input"]);
        }
    }

    #[test]
    fn notice_matches_the_fixture() {
        for case in runner()["notice"].as_array().unwrap() {
            let caps: Vec<String> = case["caps"].as_array().unwrap().iter().map(|cap| cap.as_str().unwrap().to_string()).collect();
            let got = runner_notice(case["client"].as_str().unwrap(), &caps, case["kind"].as_str(), case["platform"].as_str());
            assert_eq!(got.map(|n| Value::String(n.id().into())).unwrap_or(Value::Null), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn unsupported_matches_the_fixture() {
        for case in runner()["unsupported"].as_array().unwrap() {
            let got = runner_unsupported(case["kind"].as_str(), case["platform"].as_str());
            assert_eq!(Value::Bool(got), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn os_label_matches_the_fixture() {
        for case in runner()["osLabel"].as_array().unwrap() {
            let got = runner_os_label(case["platform"].as_str());
            assert_eq!(got.map(|label| Value::String(label.into())).unwrap_or(Value::Null), case["expected"], "{}", case["platform"]);
        }
    }

    #[test]
    fn onboarding_rows_match_the_fixture() {
        let onboarding = &runner()["onboarding"];
        assert_eq!(runner_onboarding_label(), onboarding["label"].as_str().unwrap());
        for case in onboarding["cases"].as_array().unwrap() {
            let devices: Vec<DeviceRow> = case["devices"]
                .as_array()
                .unwrap()
                .iter()
                .map(|device| {
                    serde_json::from_value(json!({
                        "id": device["id"],
                        "device_id": device["id"],
                        "label": device["label"],
                        "kind": device["kind"],
                        "platform": device["platform"],
                        "caps": device["caps"],
                        "runner": device["runner"],
                    }))
                    .unwrap()
                })
                .collect();
            let got: Vec<Value> = runner_onboarding_rows(&devices)
                .iter()
                .map(|row| {
                    json!({
                        "deviceId": row.device_id,
                        "title": row.title,
                        "notice": row.notice.map(|notice| notice.id()),
                        "checked": row.checked,
                        "disabled": row.disabled,
                    })
                })
                .collect();
            assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn runner_settings_fill_the_defaults() {
        assert_eq!(
            runner_settings(None),
            RunnerSettings { enabled: false, labels: vec![], slots: 1, timeout_min: 60, memory_max_mb: 8192, pause_when_busy: true }
        );
        let runner = runner();
        let specimen = runner_settings(Some(&runner["specimen"]["device"]["runner"]));
        assert_eq!(
            specimen,
            RunnerSettings { enabled: true, labels: vec!["gpu".into()], slots: 2, timeout_min: 60, memory_max_mb: 8192, pause_when_busy: true }
        );
        assert_eq!(runner_settings(Some(&json!({"enabled": true}))).timeout_min, 60);
    }

    #[test]
    fn job_graph_matches_the_fixture() {
        let cases = fixture()["jobGraphCases"].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        for case in &cases {
            let got = ci_job_graph(&fixture_jobs(&case["jobs"]), now(case));
            assert_eq!(json!(got), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn log_sections_match_the_fixture() {
        let cases = fixture()["logSectionsCases"].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        for case in &cases {
            let got = ci_log_sections(
                case["log"].as_str().unwrap(),
                &ci_steps_of(Some(&case["steps"])),
                case["jobRunning"].as_bool().unwrap(),
                now(case),
            );
            assert_eq!(json!(got), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn log_lines_drop_one_trailing_newline() {
        assert_eq!(ci_log_lines(""), Vec::<&str>::new());
        assert_eq!(ci_log_lines("a\nb\n"), vec!["a", "b"]);
        assert_eq!(ci_log_lines("a\n\n"), vec!["a", ""]);
    }
}
