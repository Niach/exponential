//! A run's page (`domain::ci_run`, ci-run.json) and the runner settings
//! (runner-settings.json). Ports: iOS `CiRun` + `RunnerSettings`, Android
//! `CiRun` + `RunnerSettings`.

use std::collections::HashMap;

use domain::ci_run as d;
use domain::pr_checks::{CheckGlyph, CheckTone};
use domain::rows::{CiJobRow, CiRunRow, DeviceRow};
use serde_json::{json, Value};

use crate::ci_page::{DcChecksFirst, DcCiRunStatus};
use crate::{guard, int, parse_opt_json, DcError, DcOption, DcResult};

// ── the rows ─────────────────────────────────────────────────────────────

/// A `ci_runs` row as the run page reads it (iOS `CiRun.Run`).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRun {
    pub id: String,
    pub number: i64,
    pub name: String,
    /// pending | success | failure, raw.
    pub state: String,
    pub error: Option<String>,
    pub sha: String,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub ref_name: Option<String>,
    /// `exponential` | `github`.
    pub provider: Option<String>,
    pub external_url: Option<String>,
    pub external_access: Option<String>,
    pub title: Option<String>,
    pub created_at: Option<String>,
    /// #EXP-2724: `ci_runs.conclusion` (null while pending or unknown).
    #[uniffi(default = None)]
    pub conclusion: Option<String>,
}

/// One step as the runner reports it (`ci_jobs.steps[]`, epoch ms).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiStep {
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
}

/// A `ci_jobs` row as the run page reads it (iOS `CiRun.Job`).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiJob {
    pub id: String,
    pub check: String,
    pub position: i64,
    pub status: String,
    pub conclusion: Option<String>,
    pub reason: Option<String>,
    /// The runner's label (the chips' runner list), resolved by the caller.
    pub runner_label: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
}

/// The run's pull request (the ref chip's base, the `#n` chip).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPullRequest {
    pub number: i64,
    pub base: String,
}

// ── outputs ──────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcCiTone {
    Neutral,
    Info,
    Success,
    Danger,
}

/// A check's glyph (pr-checks.json), in list order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcCheckGlyph {
    Failed,
    Running,
    Queued,
    Passed,
    Skipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcCheckTone {
    Muted,
    Green,
    Red,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiJobListRow {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub glyph: DcCheckGlyph,
    pub tone: DcCheckTone,
    pub duration: Option<String>,
    pub status: DcCiRunStatus,
    pub status_tone: DcCiTone,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunChip {
    pub id: String,
    pub label: String,
    pub icon: Option<String>,
    pub dot: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiFailureSummary {
    pub title: String,
    pub message: String,
    /// #EXP-2997: only with a recognised diagnostic (`line` is some).
    pub file: Option<String>,
    pub test: Option<String>,
    pub line: Option<i64>,
    pub exit_code: Option<String>,
}

impl From<d::CiFailureSummary> for DcCiFailureSummary {
    fn from(summary: d::CiFailureSummary) -> Self {
        let d::CiFailureSummary { title, message, file, test, line, exit_code } = summary;
        Self { title, message, file, test, line: line.map(int), exit_code }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcCiTraceStatus {
    Pending,
    Running,
    Done,
    Skipped,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiTraceItem {
    pub title: String,
    pub status: DcCiTraceStatus,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiLogView {
    pub code: String,
    /// 1-based displayed lines of the runner's errors.
    pub highlight: Vec<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcCiPrimary {
    RerunFailed,
    RerunAll,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunActions {
    pub primary: Option<DcCiPrimary>,
    /// `rerunAll` | `openExternal`.
    pub menu: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunLink {
    pub team_slug: String,
    pub run_id: String,
    pub job_id: Option<String>,
}

/// Every limit the run page reads.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunLimits {
    pub live_tail_ms: i64,
    pub log_max_lines_wide: i64,
    pub log_max_lines_phone: i64,
    /// #EXP-2439 `jobFilterAbove`: the jobs filter shows above this many jobs.
    pub job_filter_above: i64,
    /// #EXP-2997: the most lines a diagnostic's message takes.
    pub failure_lines: i64,
}

/// `devices.runner` with the defaults filled in.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcRunnerSettings {
    pub enabled: bool,
    pub labels: Vec<String>,
    pub slots: u32,
    pub timeout_min: u32,
    pub memory_max_mb: u32,
    pub pause_when_busy: bool,
}

/// runner-settings.json `limits`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcRunnerLimits {
    pub labels: i64,
    pub min_slots: u32,
    pub max_slots: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcRunnerNotice {
    Unsupported,
    Phone,
    Update,
}

/// A device as the runner onboarding reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcRunnerDevice {
    pub id: String,
    pub label: Option<String>,
    pub kind: Option<String>,
    pub platform: Option<String>,
    pub caps: Vec<String>,
    /// `devices.runner` (jsonb) as JSON text.
    pub runner_json: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcRunnerOnboardingRow {
    pub device_id: String,
    pub title: String,
    pub notice: Option<DcRunnerNotice>,
    pub checked: bool,
    pub disabled: bool,
}

// ── conversions ──────────────────────────────────────────────────────────

fn hydrate<T: serde::de::DeserializeOwned>(value: Value) -> DcResult<T> {
    serde_json::from_value(value).map_err(|err| DcError::Json { reason: err.to_string() })
}

/// The synced row the domain reads (its other columns default).
fn run_row(run: DcCiRun) -> DcResult<CiRunRow> {
    let DcCiRun {
        id,
        number,
        name,
        state,
        error,
        sha,
        started_at,
        completed_at,
        ref_name,
        provider,
        external_url,
        external_access,
        title,
        created_at,
        conclusion,
    } = run;
    hydrate(json!({
        "id": id, "number": number, "name": name, "state": state, "error": error, "sha": sha,
        "started_at": started_at, "completed_at": completed_at, "ref": ref_name, "provider": provider,
        "external_url": external_url, "external_access": external_access, "title": title, "created_at": created_at,
        "conclusion": conclusion,
    }))
}

fn job_row(job: &DcCiJob) -> DcResult<CiJobRow> {
    let DcCiJob { id, check, position, status, conclusion, reason, runner_label: _, started_at, completed_at } = job;
    hydrate(json!({
        "id": id, "check": check, "position": position, "status": status, "conclusion": conclusion,
        "reason": reason, "started_at": started_at, "completed_at": completed_at,
    }))
}

fn job_rows(jobs: &[DcCiJob]) -> DcResult<Vec<CiJobRow>> {
    jobs.iter().map(job_row).collect()
}

fn device_row(device: DcRunnerDevice) -> DcResult<DeviceRow> {
    let DcRunnerDevice { id, label, kind, platform, caps, runner_json } = device;
    let runner = parse_opt_json(runner_json)?;
    hydrate(json!({"id": id, "label": label, "kind": kind, "platform": platform, "caps": caps, "runner": runner}))
}

impl From<d::CiTone> for DcCiTone {
    fn from(t: d::CiTone) -> Self {
        match t {
            d::CiTone::Neutral => Self::Neutral,
            d::CiTone::Info => Self::Info,
            d::CiTone::Success => Self::Success,
            d::CiTone::Danger => Self::Danger,
        }
    }
}

impl From<CheckGlyph> for DcCheckGlyph {
    fn from(g: CheckGlyph) -> Self {
        match g {
            CheckGlyph::Failed => Self::Failed,
            CheckGlyph::Running => Self::Running,
            CheckGlyph::Queued => Self::Queued,
            CheckGlyph::Passed => Self::Passed,
            CheckGlyph::Skipped => Self::Skipped,
        }
    }
}

impl From<CheckTone> for DcCheckTone {
    fn from(t: CheckTone) -> Self {
        match t {
            CheckTone::Muted => Self::Muted,
            CheckTone::Green => Self::Green,
            CheckTone::Red => Self::Red,
        }
    }
}

impl From<d::CiJobListRow> for DcCiJobListRow {
    fn from(r: d::CiJobListRow) -> Self {
        let d::CiJobListRow { id, title, subtitle, glyph, tone, duration, status, status_tone } = r;
        DcCiJobListRow {
            id,
            title,
            subtitle,
            glyph: glyph.into(),
            tone: tone.into(),
            duration,
            status: status.into(),
            status_tone: status_tone.into(),
        }
    }
}

impl From<d::CiRunChip> for DcCiRunChip {
    fn from(c: d::CiRunChip) -> Self {
        let d::CiRunChip { id, label, icon, dot } = c;
        DcCiRunChip { id: id.into(), label, icon: icon.map(Into::into), dot: dot.map(Into::into) }
    }
}

impl From<DcCiStep> for d::CiStep {
    fn from(s: DcCiStep) -> Self {
        let DcCiStep { name, status, conclusion, started_at, completed_at } = s;
        d::CiStep { name, status, conclusion, started_at, completed_at }
    }
}

impl From<d::CiStep> for DcCiStep {
    fn from(s: d::CiStep) -> Self {
        let d::CiStep { name, status, conclusion, started_at, completed_at } = s;
        DcCiStep { name, status, conclusion, started_at, completed_at }
    }
}

impl From<d::CiTraceStatus> for DcCiTraceStatus {
    fn from(s: d::CiTraceStatus) -> Self {
        match s {
            d::CiTraceStatus::Pending => Self::Pending,
            d::CiTraceStatus::Running => Self::Running,
            d::CiTraceStatus::Done => Self::Done,
            d::CiTraceStatus::Skipped => Self::Skipped,
            d::CiTraceStatus::Error => Self::Error,
        }
    }
}

impl From<d::CiTraceItem> for DcCiTraceItem {
    fn from(t: d::CiTraceItem) -> Self {
        let d::CiTraceItem { title, status, description } = t;
        DcCiTraceItem { title, status: status.into(), description }
    }
}

impl From<d::CiPrimary> for DcCiPrimary {
    fn from(p: d::CiPrimary) -> Self {
        match p {
            d::CiPrimary::RerunFailed => Self::RerunFailed,
            d::CiPrimary::RerunAll => Self::RerunAll,
            d::CiPrimary::Cancel => Self::Cancel,
        }
    }
}

impl From<d::RunnerNotice> for DcRunnerNotice {
    fn from(n: d::RunnerNotice) -> Self {
        match n {
            d::RunnerNotice::Unsupported => Self::Unsupported,
            d::RunnerNotice::Phone => Self::Phone,
            d::RunnerNotice::Update => Self::Update,
        }
    }
}

fn options(pairs: Vec<(String, String)>) -> Vec<DcOption> {
    pairs.into_iter().map(|(value, label)| DcOption { label, value }).collect()
}

// ── exports: the run page ────────────────────────────────────────────────

/// ci-run.json `copy.<path>` (dotted), `""` when absent.
#[uniffi::export]
pub fn ci_run_copy(path: String) -> DcResult<String> {
    guard(|| Ok(d::copy(&path).to_string()))
}

/// ci-run.json `testIds.<key>`.
#[uniffi::export]
pub fn ci_run_test_id(key: String) -> DcResult<String> {
    guard(|| Ok(d::test_id(&key).to_string()))
}

/// `liveTailMs`, `logMaxLines`, `jobFilterAbove`.
#[uniffi::export]
pub fn ci_run_limits() -> DcResult<DcCiRunLimits> {
    guard(|| {
        let lines = &d::CI_RUN["logMaxLines"];
        Ok(DcCiRunLimits {
            live_tail_ms: d::live_tail_ms() as i64,
            log_max_lines_wide: lines["wide"].as_i64().unwrap_or(32),
            log_max_lines_phone: lines["phone"].as_i64().unwrap_or(20),
            job_filter_above: int(d::job_filter_above()),
            failure_lines: d::failure_lines() as i64,
        })
    })
}

/// `copy.title` with the run's number.
#[uniffi::export]
pub fn ci_run_title(number: i64) -> DcResult<String> {
    guard(|| Ok(d::run_title(number)))
}

/// `runStatus`: the run's status from its state, jobs and (#EXP-2724) its
/// stored conclusion.
#[uniffi::export(default(conclusion = None))]
pub fn ci_run_status(state: String, jobs: Vec<DcCiJob>, conclusion: Option<String>) -> DcResult<DcCiRunStatus> {
    guard(|| Ok(d::ci_run_status(&state, conclusion.as_deref(), &job_rows(&jobs)?).into()))
}

/// A status's tile tone.
#[uniffi::export]
pub fn ci_run_status_tone(status: DcCiRunStatus) -> DcResult<DcCiTone> {
    guard(|| Ok(d::CiRunStatus::from(status).tone().into()))
}

/// `ciJobStatus`: a job's status in the run page's terms.
#[uniffi::export]
pub fn ci_run_job_status(status: String, conclusion: Option<String>) -> DcResult<DcCiRunStatus> {
    guard(|| Ok(d::ci_job_status(&status, conclusion.as_deref()).into()))
}

/// `jobRows`: the jobs in planner order.
#[uniffi::export]
pub fn ci_run_job_rows(jobs: Vec<DcCiJob>, now_ms: i64) -> DcResult<Vec<DcCiJobListRow>> {
    guard(|| Ok(d::ci_job_rows(&job_rows(&jobs)?, now_ms).into_iter().map(Into::into).collect()))
}

/// `jobsCaption`: `1 failed · 3 passed`.
#[uniffi::export]
pub fn ci_run_jobs_caption(jobs: Vec<DcCiJob>) -> DcResult<String> {
    guard(|| {
        let pairs: Vec<(&str, Option<&str>)> = jobs.iter().map(|job| (job.status.as_str(), job.conclusion.as_deref())).collect();
        Ok(d::ci_jobs_caption(&pairs))
    })
}

/// `jobSummary`: `Failed after 8m 25s on mint` (the job's `runner_label`).
#[uniffi::export]
pub fn ci_run_job_summary(job: DcCiJob, now_ms: i64) -> DcResult<String> {
    guard(|| Ok(d::ci_job_summary(&job_row(&job)?, job.runner_label.as_deref(), now_ms)))
}

/// `chips`: status · First · ref → base · sha · #PR · author · duration · runners.
#[uniffi::export]
pub fn ci_run_chips(
    run: DcCiRun,
    jobs: Vec<DcCiJob>,
    pull_request: Option<DcCiPullRequest>,
    author: Option<String>,
    first: Option<DcChecksFirst>,
    now_ms: i64,
) -> DcResult<Vec<DcCiRunChip>> {
    guard(|| {
        let first = first.map(Into::into);
        let labels: HashMap<&str, &str> =
            jobs.iter().filter_map(|job| job.runner_label.as_deref().map(|label| (job.id.as_str(), label))).collect();
        let runner_label = |job: &CiJobRow| labels.get(job.id.as_str()).map(|label| label.to_string());
        let pull_request = pull_request.as_ref().map(|pr| (pr.number, pr.base.as_str()));
        let chips = d::ci_run_chips(&run_row(run)?, &job_rows(&jobs)?, &runner_label, pull_request, author.as_deref(), first.as_ref(), now_ms);
        Ok(chips.into_iter().map(Into::into).collect())
    })
}

/// `failureSummary`: the failed step's diagnostic, else its first error line.
#[uniffi::export]
pub fn ci_run_failure_summary(check: Option<String>, log: Option<String>) -> DcResult<Option<DcCiFailureSummary>> {
    guard(|| Ok(d::ci_failure_summary(check.as_deref(), log.as_deref()).map(Into::into)))
}

/// `defaultJob`: the requested job, else the first failing, running, first.
#[uniffi::export]
pub fn ci_run_default_job(jobs: Vec<DcCiJob>, requested: Option<String>) -> DcResult<Option<String>> {
    guard(|| Ok(d::ci_default_job(&job_rows(&jobs)?, requested.as_deref())))
}

/// A job's `steps` jsonb as steps (a malformed entry is skipped).
#[uniffi::export]
pub fn ci_run_steps_of(steps_json: Option<String>) -> DcResult<Vec<DcCiStep>> {
    guard(|| Ok(d::ci_steps_of(parse_opt_json(steps_json)?.as_ref()).into_iter().map(Into::into).collect()))
}

/// `steps`: the steps as trace items (description = the duration).
#[uniffi::export]
pub fn ci_run_steps(steps: Vec<DcCiStep>, now_ms: i64) -> DcResult<Vec<DcCiTraceItem>> {
    guard(|| {
        let steps: Vec<d::CiStep> = steps.into_iter().map(Into::into).collect();
        Ok(d::ci_steps(&steps, now_ms).into_iter().map(Into::into).collect())
    })
}

/// `logView`: the log as shown and the error lines.
#[uniffi::export]
pub fn ci_run_log_view(text: String) -> DcResult<DcCiLogView> {
    guard(|| {
        let d::CiLogView { code, highlight } = d::ci_log_view(&text);
        Ok(DcCiLogView { code, highlight: highlight.into_iter().map(int).collect() })
    })
}

/// `actions`: the primary button, the ⋯ menu; `first` (#EXP-2994) = whether
/// its pull request goes first, for a team owner.
#[uniffi::export]
pub fn ci_run_actions(run: DcCiRun, first: Option<bool>) -> DcResult<DcCiRunActions> {
    guard(|| {
        let d::CiRunActions { primary, menu } = d::ci_run_actions(&run_row(run)?, first);
        Ok(DcCiRunActions { primary: primary.map(Into::into), menu: menu.into_iter().map(Into::into).collect() })
    })
}

/// #EXP-2453: everything ONE draw of the run page reads, from one crossing
/// of the run and its jobs (the page asked ten functions before, each taking
/// the jobs across again). `selected` = the job the page shows (`None` = the
/// default job); `selected_steps` = its steps, `log` = its log as read so far;
/// `first` / `may_first` (#EXP-2994) = its pull request goes first (`by` = a
/// name) / the viewer may change that.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunPage {
    /// The job shown: `selected` when it names one of the run's, else
    /// `defaultJob`.
    pub selected: Option<String>,
    pub chips: Vec<DcCiRunChip>,
    pub actions: DcCiRunActions,
    pub job_rows: Vec<DcCiJobListRow>,
    pub jobs_caption: String,
    /// Per job (input order): `jobStatus`.
    pub job_statuses: Vec<DcCiRunStatus>,
    /// The shown job's `jobSummary`.
    pub selected_summary: Option<String>,
    /// `steps` of `selected_steps`.
    pub selected_steps: Vec<DcCiTraceItem>,
    /// `logView` of the log (empty without one).
    pub log_view: DcCiLogView,
    /// `failureSummary` of the shown job when it failed and its log is read.
    pub failure_summary: Option<DcCiFailureSummary>,
}

/// #EXP-2453: the run page's whole read ([`DcCiRunPage`]) in one call.
#[allow(clippy::too_many_arguments)]
#[uniffi::export]
pub fn ci_run_page(
    run: DcCiRun,
    jobs: Vec<DcCiJob>,
    pull_request: Option<DcCiPullRequest>,
    author: Option<String>,
    first: Option<DcChecksFirst>,
    may_first: bool,
    now_ms: i64,
    selected: Option<String>,
    selected_steps: Vec<DcCiStep>,
    log: Option<String>,
) -> DcResult<DcCiRunPage> {
    guard(|| {
        // Each table converts ONCE (the single exports convert per call).
        let rows = job_rows(&jobs)?;
        let run = run_row(run)?;
        let shown = match selected {
            Some(id) => Some(id),
            None => d::ci_default_job(&rows, None),
        };
        let job_statuses = jobs
            .iter()
            .map(|job| d::ci_job_status(&job.status, job.conclusion.as_deref()).into())
            .collect::<Vec<DcCiRunStatus>>();
        let job = shown.as_deref().and_then(|id| jobs.iter().position(|job| job.id == id));
        let failed = job.is_some_and(|at| job_statuses[at] == DcCiRunStatus::Failed);
        let labels: HashMap<&str, &str> =
            jobs.iter().filter_map(|job| job.runner_label.as_deref().map(|label| (job.id.as_str(), label))).collect();
        let runner_label = |job: &CiJobRow| labels.get(job.id.as_str()).map(|label| label.to_string());
        let pull_request = pull_request.as_ref().map(|pr| (pr.number, pr.base.as_str()));
        let pairs: Vec<(&str, Option<&str>)> = jobs.iter().map(|job| (job.status.as_str(), job.conclusion.as_deref())).collect();
        let d::CiRunActions { primary, menu } = d::ci_run_actions(&run, may_first.then_some(first.is_some()));
        let first = first.map(Into::into);
        let steps: Vec<d::CiStep> = selected_steps.into_iter().map(Into::into).collect();
        let d::CiLogView { code, highlight } = d::ci_log_view(log.as_deref().unwrap_or_default());
        Ok(DcCiRunPage {
            chips: d::ci_run_chips(&run, &rows, &runner_label, pull_request, author.as_deref(), first.as_ref(), now_ms).into_iter().map(Into::into).collect(),
            actions: DcCiRunActions { primary: primary.map(Into::into), menu: menu.into_iter().map(Into::into).collect() },
            job_rows: d::ci_job_rows(&rows, now_ms).into_iter().map(Into::into).collect(),
            jobs_caption: d::ci_jobs_caption(&pairs),
            selected_summary: job.map(|at| d::ci_job_summary(&rows[at], jobs[at].runner_label.as_deref(), now_ms)),
            selected_steps: d::ci_steps(&steps, now_ms).into_iter().map(Into::into).collect(),
            log_view: DcCiLogView { code, highlight: highlight.into_iter().map(int).collect() },
            failure_summary: d::ci_failure_summary(
                job.filter(|_| failed).map(|at| jobs[at].check.as_str()),
                if failed { log.as_deref() } else { None },
            )
            .map(Into::into),
            job_statuses,
            selected: shown,
        })
    })
}

/// An instance PATH (`/t/<team>/ci/<run>?job=<id>`) as the run page's link.
#[uniffi::export]
pub fn ci_run_link(path: String) -> DcResult<Option<DcCiRunLink>> {
    guard(|| {
        Ok(d::ci_run_link(&path).map(|link| {
            let d::CiRunLink { team_slug, run_id, job_id } = link;
            DcCiRunLink { team_slug, run_id, job_id }
        }))
    })
}

// ── exports: the runner section ──────────────────────────────────────────

/// runner-settings.json `copy.<path>`.
#[uniffi::export]
pub fn runner_copy(path: String) -> DcResult<String> {
    guard(|| Ok(d::runner_copy(&path).to_string()))
}

/// runner-settings.json `testIds.<key>`.
#[uniffi::export]
pub fn runner_test_id(key: String) -> DcResult<String> {
    guard(|| Ok(d::runner_test_id(&key).to_string()))
}

/// A device's `runner` jsonb (JSON text; None = NULL) with the defaults.
#[uniffi::export]
pub fn runner_settings(runner_json: Option<String>) -> DcResult<DcRunnerSettings> {
    guard(|| {
        let d::RunnerSettings { enabled, labels, slots, timeout_min, memory_max_mb, pause_when_busy } =
            d::runner_settings(parse_opt_json(runner_json)?.as_ref());
        Ok(DcRunnerSettings { enabled, labels, slots, timeout_min, memory_max_mb, pause_when_busy })
    })
}

/// `limits`: labels, slots.
#[uniffi::export]
pub fn runner_limits() -> DcResult<DcRunnerLimits> {
    guard(|| {
        let (min_slots, max_slots) = d::runner_slot_limits();
        Ok(DcRunnerLimits { labels: int(d::runner_max_labels()), min_slots, max_slots })
    })
}

/// `timeoutOptions`.
#[uniffi::export]
pub fn runner_timeout_options() -> DcResult<Vec<DcOption>> {
    guard(|| Ok(options(d::runner_timeout_options())))
}

/// `memoryOptions`.
#[uniffi::export]
pub fn runner_memory_options() -> DcResult<Vec<DcOption>> {
    guard(|| Ok(options(d::runner_memory_options())))
}

/// `normalizeLabel`: None = refused.
#[uniffi::export]
pub fn runner_normalize_label(input: String) -> DcResult<Option<String>> {
    guard(|| Ok(d::normalize_runner_label(&input)))
}

/// `unsupported`: the desktop app on macOS or Windows.
#[uniffi::export]
pub fn runner_unsupported(kind: Option<String>, platform: Option<String>) -> DcResult<bool> {
    guard(|| Ok(d::runner_unsupported(kind.as_deref(), platform.as_deref())))
}

/// `notice`: the section's notice.
#[uniffi::export]
pub fn runner_notice(client: String, caps: Vec<String>, kind: Option<String>, platform: Option<String>) -> DcResult<Option<DcRunnerNotice>> {
    guard(|| Ok(d::runner_notice(&client, &caps, kind.as_deref(), platform.as_deref()).map(Into::into)))
}

/// `onboarding.label`.
#[uniffi::export]
pub fn runner_onboarding_label() -> DcResult<String> {
    guard(|| Ok(d::runner_onboarding_label().to_string()))
}

/// `runnerOnboardingRows`: one row per desktop or server device.
#[uniffi::export]
pub fn runner_onboarding_rows(devices: Vec<DcRunnerDevice>) -> DcResult<Vec<DcRunnerOnboardingRow>> {
    guard(|| {
        let devices: Vec<DeviceRow> = devices.into_iter().map(device_row).collect::<DcResult<_>>()?;
        Ok(d::runner_onboarding_rows(&devices)
            .into_iter()
            .map(|row| {
                let d::RunnerOnboardingRow { device_id, title, notice, checked, disabled } = row;
                DcRunnerOnboardingRow { device_id, title, notice: notice.map(Into::into), checked, disabled }
            })
            .collect())
    })
}

/// `osLabel`: the OS label a runner always has.
#[uniffi::export]
pub fn runner_os_label(platform: Option<String>) -> DcResult<Option<String>> {
    guard(|| Ok(d::runner_os_label(platform.as_deref()).map(Into::into)))
}


// ── #EXP-2665 THE JOB GRAPH AND THE LOG VIEW ─────────────────────────────

/// A job with what the JobGraph reads beyond [`DcCiJob`]: its key in the
/// pipeline file and the keys it needs.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiGraphJobInput {
    pub job: DcCiJob,
    pub key: Option<String>,
    pub needs: Vec<String>,
}

/// One JobGraph job; `status` = the catalogue's ciStatus (passed, failed,
/// running, queued, cancelled, skipped).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiGraphJob {
    pub id: String,
    pub name: String,
    pub status: String,
    pub duration: Option<String>,
    pub needs: Vec<String>,
}

/// One LogView section (a `##[group]` of the log).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiLogSection {
    pub status: String,
    pub duration: Option<String>,
}

/// `ciJobGraph` (ci-run.json `jobGraphCases`): the run's jobs as the
/// JobGraph's, planner order, `needs` = job ids.
#[uniffi::export]
pub fn ci_run_job_graph(jobs: Vec<DcCiGraphJobInput>, now_ms: i64) -> DcResult<Vec<DcCiGraphJob>> {
    guard(|| {
        let rows = jobs
            .into_iter()
            .map(|input| {
                let mut row = job_row(&input.job)?;
                row.key = input.key;
                row.needs = Some(domain::rows::RawJson::from_value(&json!(input.needs)));
                Ok(row)
            })
            .collect::<DcResult<Vec<CiJobRow>>>()?;
        Ok(d::ci_job_graph(&rows, now_ms)
            .into_iter()
            .map(|job| DcCiGraphJob { id: job.id, name: job.name, status: job.status.into(), duration: job.duration, needs: job.needs })
            .collect())
    })
}

/// `ciLogLines`: the log's lines as LogView takes them.
#[uniffi::export]
pub fn ci_run_log_lines(text: String) -> DcResult<Vec<String>> {
    guard(|| Ok(d::ci_log_lines(&text).into_iter().map(str::to_string).collect()))
}

/// `ciLogSections` (ci-run.json `logSectionsCases`): one section per
/// `##[group]`, its step's status and duration.
#[uniffi::export]
pub fn ci_run_log_sections(text: String, steps: Vec<DcCiStep>, job_running: bool, now_ms: i64) -> DcResult<Vec<DcCiLogSection>> {
    guard(|| {
        let steps: Vec<d::CiStep> = steps.into_iter().map(Into::into).collect();
        Ok(d::ci_log_sections(&text, &steps, job_running, now_ms)
            .into_iter()
            .map(|section| DcCiLogSection { status: section.status.into(), duration: section.duration })
            .collect())
    })
}
