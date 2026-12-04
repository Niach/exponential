//! The CI page (`domain::ci_page`, ci-page.json): the overview (Needs you,
//! Running now, the finished runs by day), the merge queue, the runners.
//! Ports: iOS `CiPage` (+ `CiPageQueue`, `CiPageOverview`), Android `CiPage`.

use domain::ci_page as d;
use domain::ci_run::CiRunStatus;
use domain::nav_badges::CountBadgeTone;

use std::sync::{Arc, Mutex};

use crate::{guard, int, DcOption, DcResult};

// ── the input ────────────────────────────────────────────────────────────

/// A `ci_runs` row as the page reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPageRun {
    pub id: String,
    pub repository_id: String,
    pub number: i64,
    pub name: String,
    pub sha: String,
    /// The run's git ref (`ci_runs.ref`).
    pub ref_name: Option<String>,
    pub trigger: String,
    pub state: String,
    pub pull_request_id: Option<String>,
    pub created_by_user_id: Option<String>,
    pub provider: String,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub created_at: String,
    pub title: Option<String>,
    pub merge_train_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPageUser {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPageJob {
    pub id: String,
    pub run_id: String,
    pub check: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub runs_on: Vec<String>,
    pub runner_device_id: Option<String>,
    pub provider: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPageRepo {
    pub id: String,
    pub full_name: String,
    pub default_branch: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPagePr {
    pub id: String,
    pub number: i64,
    pub title: String,
    pub repository_id: String,
    pub root_session_id: Option<String>,
    pub base: String,
    pub state: String,
    pub merge_state: Option<String>,
    pub merge_wait: Option<String>,
    pub merge_hold: Option<String>,
    pub merge_now: bool,
    pub merge_attempts: i64,
    pub merge_position: Option<i64>,
    pub merge_train_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPageTrain {
    pub id: String,
    pub repository_id: String,
    pub base: String,
    pub base_sha: Option<String>,
    pub units: Vec<Vec<String>>,
    pub state: String,
    pub attempt: i64,
    pub bisect_of: Option<String>,
    pub pending: Vec<Vec<Vec<String>>>,
    pub untested: bool,
    pub tested_sha: Option<String>,
    pub created_at: String,
    pub finished_at: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPageTrainEvent {
    pub id: String,
    pub repository_id: String,
    pub pull_request_id: String,
    pub merge_train_id: Option<String>,
    pub kind: String,
    pub base: String,
    pub attempt: i64,
    pub reason: Option<String>,
    pub checks: Vec<String>,
    pub ci_job_id: Option<String>,
    pub job_url: Option<String>,
    pub files: Vec<String>,
    pub sha: Option<String>,
    pub by_user_id: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPageSession {
    pub id: String,
    pub user_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPageRunner {
    pub id: String,
    pub label: String,
    pub platform: Option<String>,
    pub labels: Vec<String>,
    pub slots: i64,
    pub last_seen_at: Option<String>,
}

/// Everything the page reads (the synced rows, the viewer, the clock).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPageInput {
    pub runs: Vec<DcCiPageRun>,
    pub jobs: Vec<DcCiPageJob>,
    pub repos: Vec<DcCiPageRepo>,
    pub pull_requests: Vec<DcCiPagePr>,
    pub sessions: Vec<DcCiPageSession>,
    pub runners: Vec<DcCiPageRunner>,
    pub users: Vec<DcCiPageUser>,
    pub trains: Vec<DcCiPageTrain>,
    pub train_events: Vec<DcCiPageTrainEvent>,
    pub viewer_id: String,
    /// ISO now.
    pub now: String,
    pub utc_offset_minutes: i64,
}

// ── enums ────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcCiSource {
    Exponential,
    Github,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcCiFilter {
    All,
    Running,
    Failed,
    Mine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcCiTab {
    Overview,
    Train,
    Runners,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcCiRunKind {
    Train,
    PullRequest,
    Release,
    Branch,
}

/// A run's (or job's) status on the CI surfaces (shared with `ci_run`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcCiRunStatus {
    Queued,
    Running,
    Passed,
    Failed,
    Cancelled,
}

/// The Runs filter (`None` = All).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunFilter {
    pub status: Option<DcCiFilter>,
    pub repository_id: Option<String>,
    pub source: Option<DcCiSource>,
}

// ── outputs ──────────────────────────────────────────────────────────────

/// `statusTones`: (glyph, tone) of a status.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiStatusTone {
    pub glyph: String,
    pub tone: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunListRow {
    pub id: String,
    pub status: String,
    pub status_label: String,
    pub glyph: String,
    pub tone: String,
    pub title: String,
    pub workflow: String,
    pub repository_id: String,
    pub repository: String,
    pub repo: String,
    pub ref_name: String,
    pub sha: String,
    pub trigger: String,
    pub source: String,
    pub source_label: String,
    pub source_icon: String,
    pub duration: Option<String>,
    pub at: String,
    pub author: Option<DcCiPageUser>,
    pub kind: DcCiRunKind,
    pub identifier: Option<String>,
    pub subtitle: String,
    pub phone_subtitle: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunGroup {
    /// The local day `yyyy-mm-dd`.
    pub id: String,
    pub title: String,
    pub rows: Vec<DcCiRunListRow>,
}

/// The toolbar's runner chip.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunnerChip {
    pub label: String,
    pub online: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiNeedsRow {
    pub id: String,
    pub pull_request_id: Option<String>,
    pub run_id: Option<String>,
    pub title: String,
    pub subtitle: String,
    pub phone_subtitle: String,
    pub glyph: String,
    pub tone: String,
    pub action: Option<String>,
    pub job_id: Option<String>,
    pub url: Option<String>,
    pub at: String,
}

/// A destination's count badge (`count` 0 = none; tone `attention` | `muted`).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCountBadge {
    pub count: i64,
    pub tone: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiLiveRow {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub phone_subtitle: String,
    pub glyph: String,
    pub tone: String,
    pub meta: String,
    pub progress: Option<i64>,
    pub run_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiQueueMember {
    pub pull_request_id: String,
    pub identifier: String,
    pub title: String,
    pub author: Option<DcCiPageUser>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiQueueNow {
    pub train_id: String,
    pub title: String,
    pub subtitle: String,
    pub members: Vec<DcCiQueueMember>,
    pub status: String,
    pub run_id: Option<String>,
    pub elapsed: String,
    pub eta: Option<String>,
    pub progress: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiQueueRow {
    pub id: String,
    pub pull_request_id: String,
    pub identifier: String,
    pub title: String,
    pub subtitle: String,
    pub glyph: String,
    pub tone: String,
    pub at: Option<String>,
    pub action: Option<String>,
    pub run_id: Option<String>,
    pub job_id: Option<String>,
    pub url: Option<String>,
    pub menu: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiQueueRepo {
    pub repository_id: String,
    pub title: String,
    pub caption: String,
    pub phone_caption: String,
    pub in_queue: i64,
    pub quiet: bool,
    pub quiet_caption: String,
    pub testing: Vec<DcCiQueueNow>,
    pub up_next: Vec<DcCiQueueRow>,
    pub waiting: Vec<DcCiQueueRow>,
    pub sent_back: Vec<DcCiQueueRow>,
    pub landed: Vec<DcCiQueueRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiTrainEta {
    pub eta: String,
    pub progress: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunnerRow {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub online: bool,
    pub busy: Option<String>,
    pub queue: Option<String>,
    pub offline_since: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiTabCounts {
    pub overview: i64,
    pub train: i64,
    pub runners: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunOutcome {
    pub pull_request_id: String,
    pub identifier: String,
    pub title: String,
    pub text: String,
    pub glyph: String,
    pub tone: String,
    pub job_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunContext {
    pub kind: DcCiRunKind,
    pub badge: String,
    pub title: Option<String>,
    pub caption: Option<String>,
    pub outcome: Vec<DcCiRunOutcome>,
}

/// #EXP-2452: everything ONE tab of the page reads, from one crossing of the
/// input (a recompute marshals the rows once, not once per section). The
/// other tabs' parts stay empty.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPageSnapshot {
    pub tab_counts: DcCiTabCounts,
    /// Overview: the Repository picker's options.
    pub repo_options: Vec<DcOption>,
    /// Overview: the toolbar's runner chip.
    pub runner_chip: Option<DcCiRunnerChip>,
    /// Overview: the finished runs of the filter by day.
    pub run_groups: Vec<DcCiRunGroup>,
    /// Overview: Needs you (every repository; the caller narrows).
    pub needs_you: Vec<DcCiNeedsRow>,
    /// Overview: Running now (of `repository_id` when given).
    pub running_now: Vec<DcCiLiveRow>,
    /// Merge queue: every repository.
    pub queue: Vec<DcCiQueueRepo>,
    /// Runners.
    pub runner_rows: Vec<DcCiRunnerRow>,
}

// ── conversions (exhaustive: a new domain field fails to compile here) ───

impl From<DcCiPageRun> for d::CiPageRun {
    fn from(r: DcCiPageRun) -> Self {
        let DcCiPageRun {
            id,
            repository_id,
            number,
            name,
            sha,
            ref_name,
            trigger,
            state,
            pull_request_id,
            created_by_user_id,
            provider,
            started_at,
            completed_at,
            created_at,
            title,
            merge_train_id,
        } = r;
        d::CiPageRun {
            id,
            repository_id,
            number,
            name,
            sha,
            r#ref: ref_name,
            trigger,
            state,
            pull_request_id,
            created_by_user_id,
            provider,
            started_at,
            completed_at,
            created_at,
            title,
            merge_train_id,
        }
    }
}

impl From<d::CiPageRun> for DcCiPageRun {
    fn from(r: d::CiPageRun) -> Self {
        let d::CiPageRun {
            id,
            repository_id,
            number,
            name,
            sha,
            r#ref,
            trigger,
            state,
            pull_request_id,
            created_by_user_id,
            provider,
            started_at,
            completed_at,
            created_at,
            title,
            merge_train_id,
        } = r;
        DcCiPageRun {
            id,
            repository_id,
            number,
            name,
            sha,
            ref_name: r#ref,
            trigger,
            state,
            pull_request_id,
            created_by_user_id,
            provider,
            started_at,
            completed_at,
            created_at,
            title,
            merge_train_id,
        }
    }
}

impl From<DcCiPageUser> for d::CiPageUser {
    fn from(u: DcCiPageUser) -> Self {
        let DcCiPageUser { id, name, image } = u;
        d::CiPageUser { id, name, image }
    }
}

impl From<d::CiPageUser> for DcCiPageUser {
    fn from(u: d::CiPageUser) -> Self {
        let d::CiPageUser { id, name, image } = u;
        DcCiPageUser { id, name, image }
    }
}

impl From<DcCiPageJob> for d::CiPageJob {
    fn from(j: DcCiPageJob) -> Self {
        let DcCiPageJob { id, run_id, check, status, conclusion, runs_on, runner_device_id, provider } = j;
        d::CiPageJob { id, run_id, check, status, conclusion, runs_on, runner_device_id, provider }
    }
}

impl From<d::CiPageJob> for DcCiPageJob {
    fn from(j: d::CiPageJob) -> Self {
        let d::CiPageJob { id, run_id, check, status, conclusion, runs_on, runner_device_id, provider } = j;
        DcCiPageJob { id, run_id, check, status, conclusion, runs_on, runner_device_id, provider }
    }
}

impl From<DcCiPageRepo> for d::CiPageRepo {
    fn from(r: DcCiPageRepo) -> Self {
        let DcCiPageRepo { id, full_name, default_branch } = r;
        d::CiPageRepo { id, full_name, default_branch }
    }
}

impl From<d::CiPageRepo> for DcCiPageRepo {
    fn from(r: d::CiPageRepo) -> Self {
        let d::CiPageRepo { id, full_name, default_branch } = r;
        DcCiPageRepo { id, full_name, default_branch }
    }
}

impl From<DcCiPagePr> for d::CiPagePr {
    fn from(p: DcCiPagePr) -> Self {
        let DcCiPagePr {
            id,
            number,
            title,
            repository_id,
            root_session_id,
            base,
            state,
            merge_state,
            merge_wait,
            merge_hold,
            merge_now,
            merge_attempts,
            merge_position,
            merge_train_id,
        } = p;
        d::CiPagePr {
            id,
            number,
            title,
            repository_id,
            root_session_id,
            base,
            state,
            merge_state,
            merge_wait,
            merge_hold,
            merge_now,
            merge_attempts,
            merge_position,
            merge_train_id,
        }
    }
}

impl From<d::CiPagePr> for DcCiPagePr {
    fn from(p: d::CiPagePr) -> Self {
        let d::CiPagePr {
            id,
            number,
            title,
            repository_id,
            root_session_id,
            base,
            state,
            merge_state,
            merge_wait,
            merge_hold,
            merge_now,
            merge_attempts,
            merge_position,
            merge_train_id,
        } = p;
        DcCiPagePr {
            id,
            number,
            title,
            repository_id,
            root_session_id,
            base,
            state,
            merge_state,
            merge_wait,
            merge_hold,
            merge_now,
            merge_attempts,
            merge_position,
            merge_train_id,
        }
    }
}

impl From<DcCiPageTrain> for d::CiPageTrain {
    fn from(t: DcCiPageTrain) -> Self {
        let DcCiPageTrain {
            id,
            repository_id,
            base,
            base_sha,
            units,
            state,
            attempt,
            bisect_of,
            pending,
            untested,
            tested_sha,
            created_at,
            finished_at,
        } = t;
        d::CiPageTrain {
            id,
            repository_id,
            base,
            base_sha,
            units,
            state,
            attempt,
            bisect_of,
            pending,
            untested,
            tested_sha,
            created_at,
            finished_at,
        }
    }
}

impl From<d::CiPageTrain> for DcCiPageTrain {
    fn from(t: d::CiPageTrain) -> Self {
        let d::CiPageTrain {
            id,
            repository_id,
            base,
            base_sha,
            units,
            state,
            attempt,
            bisect_of,
            pending,
            untested,
            tested_sha,
            created_at,
            finished_at,
        } = t;
        DcCiPageTrain {
            id,
            repository_id,
            base,
            base_sha,
            units,
            state,
            attempt,
            bisect_of,
            pending,
            untested,
            tested_sha,
            created_at,
            finished_at,
        }
    }
}

impl From<DcCiPageTrainEvent> for d::CiPageTrainEvent {
    fn from(e: DcCiPageTrainEvent) -> Self {
        let DcCiPageTrainEvent {
            id,
            repository_id,
            pull_request_id,
            merge_train_id,
            kind,
            base,
            attempt,
            reason,
            checks,
            ci_job_id,
            job_url,
            files,
            sha,
            by_user_id,
            created_at,
        } = e;
        d::CiPageTrainEvent {
            id,
            repository_id,
            pull_request_id,
            merge_train_id,
            kind,
            base,
            attempt,
            reason,
            checks,
            ci_job_id,
            job_url,
            files,
            sha,
            by_user_id,
            created_at,
        }
    }
}

impl From<d::CiPageTrainEvent> for DcCiPageTrainEvent {
    fn from(e: d::CiPageTrainEvent) -> Self {
        let d::CiPageTrainEvent {
            id,
            repository_id,
            pull_request_id,
            merge_train_id,
            kind,
            base,
            attempt,
            reason,
            checks,
            ci_job_id,
            job_url,
            files,
            sha,
            by_user_id,
            created_at,
        } = e;
        DcCiPageTrainEvent {
            id,
            repository_id,
            pull_request_id,
            merge_train_id,
            kind,
            base,
            attempt,
            reason,
            checks,
            ci_job_id,
            job_url,
            files,
            sha,
            by_user_id,
            created_at,
        }
    }
}

impl From<DcCiPageSession> for d::CiPageSession {
    fn from(s: DcCiPageSession) -> Self {
        let DcCiPageSession { id, user_id } = s;
        d::CiPageSession { id, user_id }
    }
}

impl From<d::CiPageSession> for DcCiPageSession {
    fn from(s: d::CiPageSession) -> Self {
        let d::CiPageSession { id, user_id } = s;
        DcCiPageSession { id, user_id }
    }
}

impl From<DcCiPageRunner> for d::CiPageRunner {
    fn from(r: DcCiPageRunner) -> Self {
        let DcCiPageRunner { id, label, platform, labels, slots, last_seen_at } = r;
        d::CiPageRunner { id, label, platform, labels, slots, last_seen_at }
    }
}

impl From<d::CiPageRunner> for DcCiPageRunner {
    fn from(r: d::CiPageRunner) -> Self {
        let d::CiPageRunner { id, label, platform, labels, slots, last_seen_at } = r;
        DcCiPageRunner { id, label, platform, labels, slots, last_seen_at }
    }
}

fn all<A, B: From<A>>(items: Vec<A>) -> Vec<B> {
    items.into_iter().map(B::from).collect()
}

impl From<DcCiPageInput> for d::CiPageInput {
    fn from(i: DcCiPageInput) -> Self {
        let DcCiPageInput {
            runs,
            jobs,
            repos,
            pull_requests,
            sessions,
            runners,
            users,
            trains,
            train_events,
            viewer_id,
            now,
            utc_offset_minutes,
        } = i;
        d::CiPageInput {
            runs: all(runs),
            jobs: all(jobs),
            repos: all(repos),
            pull_requests: all(pull_requests),
            sessions: all(sessions),
            runners: all(runners),
            users: all(users),
            trains: all(trains),
            train_events: all(train_events),
            viewer_id,
            now,
            utc_offset_minutes,
        }
    }
}

impl From<d::CiPageInput> for DcCiPageInput {
    fn from(i: d::CiPageInput) -> Self {
        let d::CiPageInput {
            runs,
            jobs,
            repos,
            pull_requests,
            sessions,
            runners,
            users,
            trains,
            train_events,
            viewer_id,
            now,
            utc_offset_minutes,
        } = i;
        DcCiPageInput {
            runs: all(runs),
            jobs: all(jobs),
            repos: all(repos),
            pull_requests: all(pull_requests),
            sessions: all(sessions),
            runners: all(runners),
            users: all(users),
            trains: all(trains),
            train_events: all(train_events),
            viewer_id,
            now,
            utc_offset_minutes,
        }
    }
}

impl From<d::CiSource> for DcCiSource {
    fn from(s: d::CiSource) -> Self {
        match s {
            d::CiSource::Exponential => Self::Exponential,
            d::CiSource::Github => Self::Github,
        }
    }
}

impl From<DcCiSource> for d::CiSource {
    fn from(s: DcCiSource) -> Self {
        match s {
            DcCiSource::Exponential => Self::Exponential,
            DcCiSource::Github => Self::Github,
        }
    }
}

impl From<DcCiFilter> for d::CiFilter {
    fn from(f: DcCiFilter) -> Self {
        match f {
            DcCiFilter::All => Self::All,
            DcCiFilter::Running => Self::Running,
            DcCiFilter::Failed => Self::Failed,
            DcCiFilter::Mine => Self::Mine,
        }
    }
}

impl From<DcCiTab> for d::CiTab {
    fn from(t: DcCiTab) -> Self {
        match t {
            DcCiTab::Overview => Self::Overview,
            DcCiTab::Train => Self::Train,
            DcCiTab::Runners => Self::Runners,
        }
    }
}

impl From<d::CiRunKind> for DcCiRunKind {
    fn from(k: d::CiRunKind) -> Self {
        match k {
            d::CiRunKind::Train => Self::Train,
            d::CiRunKind::PullRequest => Self::PullRequest,
            d::CiRunKind::Release => Self::Release,
            d::CiRunKind::Branch => Self::Branch,
        }
    }
}

impl From<DcCiRunKind> for d::CiRunKind {
    fn from(k: DcCiRunKind) -> Self {
        match k {
            DcCiRunKind::Train => Self::Train,
            DcCiRunKind::PullRequest => Self::PullRequest,
            DcCiRunKind::Release => Self::Release,
            DcCiRunKind::Branch => Self::Branch,
        }
    }
}

impl From<CiRunStatus> for DcCiRunStatus {
    fn from(s: CiRunStatus) -> Self {
        match s {
            CiRunStatus::Queued => Self::Queued,
            CiRunStatus::Running => Self::Running,
            CiRunStatus::Passed => Self::Passed,
            CiRunStatus::Failed => Self::Failed,
            CiRunStatus::Cancelled => Self::Cancelled,
        }
    }
}

impl From<DcCiRunStatus> for CiRunStatus {
    fn from(s: DcCiRunStatus) -> Self {
        match s {
            DcCiRunStatus::Queued => Self::Queued,
            DcCiRunStatus::Running => Self::Running,
            DcCiRunStatus::Passed => Self::Passed,
            DcCiRunStatus::Failed => Self::Failed,
            DcCiRunStatus::Cancelled => Self::Cancelled,
        }
    }
}

impl From<DcCiRunFilter> for d::CiRunFilter {
    fn from(f: DcCiRunFilter) -> Self {
        let DcCiRunFilter { status, repository_id, source } = f;
        d::CiRunFilter { status: status.map(Into::into).unwrap_or_default(), repository_id, source: source.map(Into::into) }
    }
}

impl From<d::CiRunListRow> for DcCiRunListRow {
    fn from(r: d::CiRunListRow) -> Self {
        let d::CiRunListRow {
            id,
            status,
            status_label,
            glyph,
            tone,
            title,
            workflow,
            repository_id,
            repository,
            repo,
            r#ref,
            sha,
            trigger,
            source,
            source_label,
            source_icon,
            duration,
            at,
            author,
            kind,
            identifier,
            subtitle,
            phone_subtitle,
        } = r;
        DcCiRunListRow {
            id,
            status: status.into(),
            status_label,
            glyph: glyph.into(),
            tone: tone.into(),
            title,
            workflow,
            repository_id,
            repository,
            repo,
            ref_name: r#ref,
            sha,
            trigger,
            source: source.into(),
            source_label,
            source_icon: source_icon.into(),
            duration,
            at,
            author: author.map(Into::into),
            kind: kind.into(),
            identifier,
            subtitle,
            phone_subtitle,
        }
    }
}

impl From<d::CiRunGroup> for DcCiRunGroup {
    fn from(g: d::CiRunGroup) -> Self {
        let d::CiRunGroup { id, title, rows } = g;
        DcCiRunGroup { id, title, rows: all(rows) }
    }
}

impl From<d::CiOption> for DcOption {
    fn from(o: d::CiOption) -> Self {
        let d::CiOption { label, value } = o;
        DcOption { label, value }
    }
}

impl From<d::CiNeedsRow> for DcCiNeedsRow {
    fn from(r: d::CiNeedsRow) -> Self {
        let d::CiNeedsRow { id, pull_request_id, run_id, title, subtitle, phone_subtitle, glyph, tone, action, job_id, url, at } = r;
        DcCiNeedsRow {
            id,
            pull_request_id,
            run_id,
            title,
            subtitle,
            phone_subtitle,
            glyph: glyph.into(),
            tone: tone.into(),
            action: action.map(Into::into),
            job_id,
            url,
            at,
        }
    }
}

impl From<d::CiLiveRow> for DcCiLiveRow {
    fn from(r: d::CiLiveRow) -> Self {
        let d::CiLiveRow { id, title, subtitle, phone_subtitle, glyph, tone, meta, progress, run_id } = r;
        DcCiLiveRow { id, title, subtitle, phone_subtitle, glyph: glyph.into(), tone: tone.into(), meta, progress, run_id }
    }
}

impl From<d::CiQueueMember> for DcCiQueueMember {
    fn from(m: d::CiQueueMember) -> Self {
        let d::CiQueueMember { pull_request_id, identifier, title, author } = m;
        DcCiQueueMember { pull_request_id, identifier, title, author: author.map(Into::into) }
    }
}

impl From<d::CiQueueNow> for DcCiQueueNow {
    fn from(n: d::CiQueueNow) -> Self {
        let d::CiQueueNow { train_id, title, subtitle, members, status, run_id, elapsed, eta, progress } = n;
        DcCiQueueNow { train_id, title, subtitle, members: all(members), status: status.into(), run_id, elapsed, eta, progress }
    }
}

impl From<d::CiQueueRow> for DcCiQueueRow {
    fn from(r: d::CiQueueRow) -> Self {
        let d::CiQueueRow { id, pull_request_id, identifier, title, subtitle, glyph, tone, at, action, run_id, job_id, url, menu } = r;
        DcCiQueueRow {
            id,
            pull_request_id,
            identifier,
            title,
            subtitle,
            glyph: glyph.into(),
            tone: tone.into(),
            at,
            action: action.map(Into::into),
            run_id,
            job_id,
            url,
            menu,
        }
    }
}

impl From<d::CiQueueRepo> for DcCiQueueRepo {
    fn from(r: d::CiQueueRepo) -> Self {
        let d::CiQueueRepo {
            repository_id,
            title,
            caption,
            phone_caption,
            in_queue,
            quiet,
            quiet_caption,
            testing,
            up_next,
            waiting,
            sent_back,
            landed,
        } = r;
        DcCiQueueRepo {
            repository_id,
            title,
            caption,
            phone_caption,
            in_queue: int(in_queue),
            quiet,
            quiet_caption,
            testing: all(testing),
            up_next: all(up_next),
            waiting: all(waiting),
            sent_back: all(sent_back),
            landed: all(landed),
        }
    }
}

impl From<d::CiTrainEta> for DcCiTrainEta {
    fn from(e: d::CiTrainEta) -> Self {
        let d::CiTrainEta { eta, progress } = e;
        DcCiTrainEta { eta, progress }
    }
}

impl From<d::CiRunnerRow> for DcCiRunnerRow {
    fn from(r: d::CiRunnerRow) -> Self {
        let d::CiRunnerRow { id, title, subtitle, online, busy, queue, offline_since } = r;
        DcCiRunnerRow { id, title, subtitle, online, busy, queue, offline_since }
    }
}

impl From<d::CiTabCounts> for DcCiTabCounts {
    fn from(c: d::CiTabCounts) -> Self {
        let d::CiTabCounts { overview, train, runners } = c;
        DcCiTabCounts { overview: int(overview), train: int(train), runners: int(runners) }
    }
}

impl From<d::CiRunOutcome> for DcCiRunOutcome {
    fn from(o: d::CiRunOutcome) -> Self {
        let d::CiRunOutcome { pull_request_id, identifier, title, text, glyph, tone, job_id } = o;
        DcCiRunOutcome { pull_request_id, identifier, title, text, glyph, tone, job_id }
    }
}

impl From<d::CiRunContext> for DcCiRunContext {
    fn from(c: d::CiRunContext) -> Self {
        let d::CiRunContext { kind, badge, title, caption, outcome } = c;
        DcCiRunContext { kind: kind.into(), badge, title, caption, outcome: all(outcome) }
    }
}

fn kinds_of(kinds: Option<Vec<DcCiRunKind>>) -> Option<Vec<d::CiRunKind>> {
    kinds.map(all)
}

// ── exports ──────────────────────────────────────────────────────────────

/// ci-page.json `copy.<path>` (dotted), `""` when absent.
#[uniffi::export]
pub fn ci_page_copy(path: String) -> DcResult<String> {
    guard(|| Ok(d::copy(&path).to_string()))
}

/// ci-page.json `testIds.<key>`.
#[uniffi::export]
pub fn ci_page_test_id(key: String) -> DcResult<String> {
    guard(|| Ok(d::test_id(&key).to_string()))
}

/// A tab's label (`copy.tabs`, phones `copy.phoneTabs`).
#[uniffi::export]
pub fn ci_page_tab_label(tab: DcCiTab, phone: bool) -> DcResult<String> {
    guard(|| Ok(d::CiTab::from(tab).label(phone).to_string()))
}

/// The Kind picker's label (`None` = all kinds).
#[uniffi::export]
pub fn ci_page_kind_filter_label(kind: Option<DcCiRunKind>) -> DcResult<String> {
    guard(|| Ok(d::kind_filter_label(kind.map(Into::into)).to_string()))
}

/// `ciSource`: anything but `github` is ours.
#[uniffi::export]
pub fn ci_page_source(provider: String) -> DcResult<DcCiSource> {
    guard(|| Ok(d::ci_source(&provider).into()))
}

/// `statusTones`: a status's glyph and tone.
#[uniffi::export]
pub fn ci_page_status_tone(status: DcCiRunStatus) -> DcResult<DcCiStatusTone> {
    guard(|| {
        let (glyph, tone) = d::status_tone(status.into());
        Ok(DcCiStatusTone { glyph: glyph.into(), tone: tone.into() })
    })
}

/// `mine`: the viewer started the run, or its pull request's chat is theirs.
#[uniffi::export]
pub fn ci_page_is_mine(
    run: DcCiPageRun,
    viewer_id: String,
    pull_requests: Vec<DcCiPagePr>,
    sessions: Vec<DcCiPageSession>,
) -> DcResult<bool> {
    guard(|| Ok(d::ci_is_mine(&run.into(), &viewer_id, &all(pull_requests), &all(sessions))))
}

/// `ciRunKind`: what a run is for.
#[uniffi::export]
pub fn ci_page_run_kind(run: DcCiPageRun, repos: Vec<DcCiPageRepo>) -> DcResult<DcCiRunKind> {
    guard(|| Ok(d::ci_run_kind(&run.into(), &all(repos)).into()))
}

/// A repository's full name (copy.unknownRepository while not synced).
#[uniffi::export]
pub fn ci_page_repo_name(repos: Vec<DcCiPageRepo>, id: String) -> DcResult<String> {
    guard(|| Ok(d::repo_name(&all(repos), &id)))
}

/// `ciRunRow`: one row (the run page's header reuses it; lists use
/// [`ci_page_run_list`] / [`ci_page_run_groups`]).
#[uniffi::export]
pub fn ci_page_run_row(run: DcCiPageRun, input: DcCiPageInput) -> DcResult<DcCiRunListRow> {
    guard(|| Ok(d::ci_run_row(&run.into(), &input.into()).into()))
}

/// `ciRunList`: the filter's runs (of `kinds` when given), newest first.
#[uniffi::export]
pub fn ci_page_run_list(input: DcCiPageInput, filter: DcCiRunFilter, kinds: Option<Vec<DcCiRunKind>>) -> DcResult<Vec<DcCiRunListRow>> {
    guard(|| Ok(all(d::ci_run_list(&input.into(), &filter.into(), kinds_of(kinds).as_deref()))))
}

/// `ciDayTitle`: Today, Yesterday, else `27 Nov` (+ the year).
#[uniffi::export]
pub fn ci_page_day_title(day: String, now: String, utc_offset_minutes: i64) -> DcResult<String> {
    guard(|| Ok(d::ci_day_title(&day, &now, utc_offset_minutes)))
}

/// `ciRunGroups`: the finished runs of the filter, one section per local day.
#[uniffi::export]
pub fn ci_page_run_groups(input: DcCiPageInput, filter: DcCiRunFilter, kinds: Option<Vec<DcCiRunKind>>) -> DcResult<Vec<DcCiRunGroup>> {
    guard(|| Ok(all(d::ci_run_groups(&input.into(), &filter.into(), kinds_of(kinds).as_deref()))))
}

/// `ciRepoOptions`: All repositories, then every repository with a run.
#[uniffi::export]
pub fn ci_page_repo_options(input: DcCiPageInput) -> DcResult<Vec<DcOption>> {
    guard(|| Ok(all(d::ci_repo_options(&input.into()))))
}

/// `ciRunnerChip`: `{online} of {total} runners`; None without runners.
#[uniffi::export]
pub fn ci_page_runner_chip(input: DcCiPageInput) -> DcResult<Option<DcCiRunnerChip>> {
    guard(|| Ok(d::ci_runner_chip(&input.into()).map(|(label, online)| DcCiRunnerChip { label, online })))
}

/// A runner's labels (its OS label first).
#[uniffi::export]
pub fn ci_page_runner_labels(runner: DcCiPageRunner) -> DcResult<Vec<String>> {
    guard(|| Ok(d::ci_runner_labels(&runner.into())))
}

/// `ciRunnerRows`: the Runners tab.
#[uniffi::export]
pub fn ci_page_runner_rows(input: DcCiPageInput) -> DcResult<Vec<DcCiRunnerRow>> {
    guard(|| Ok(all(d::ci_runner_rows(&input.into()))))
}

/// `ciTabCounts`: the tabs' counts.
#[uniffi::export]
pub fn ci_page_tab_counts(input: DcCiPageInput) -> DcResult<DcCiTabCounts> {
    guard(|| Ok(d::ci_tab_counts(&input.into()).into()))
}

/// NEEDS YOU (`ciNeedsYou`).
#[uniffi::export]
pub fn ci_page_needs_you(input: DcCiPageInput) -> DcResult<Vec<DcCiNeedsRow>> {
    guard(|| Ok(all(d::ci_needs_you(&input.into()))))
}

/// The CI destination's badge (Needs you's count).
#[uniffi::export]
pub fn ci_page_badge(input: DcCiPageInput) -> DcResult<DcCountBadge> {
    guard(|| {
        let badge = d::ci_badge(&input.into());
        let tone = match badge.tone {
            CountBadgeTone::Attention => "attention",
            CountBadgeTone::Muted => "muted",
        };
        Ok(DcCountBadge { count: int(badge.count), tone: tone.into() })
    })
}

/// RUNNING NOW (`ciRunningNow`), of one repository when given.
#[uniffi::export]
pub fn ci_page_running_now(input: DcCiPageInput, repository_id: Option<String>) -> DcResult<Vec<DcCiLiveRow>> {
    guard(|| Ok(all(d::ci_running_now(&input.into(), repository_id.as_deref()))))
}

/// `ciTypicalTrainMs`: the median merge queue run of a repository.
#[uniffi::export]
pub fn ci_page_typical_train_ms(input: DcCiPageInput, repository_id: String) -> DcResult<Option<i64>> {
    guard(|| Ok(d::ci_typical_train_ms(&input.into(), &repository_id)))
}

/// `ciTrainEta`: `~4 min left` and the progress, None without a typical run.
#[uniffi::export]
pub fn ci_page_train_eta(typical_ms: Option<i64>, elapsed_ms: i64) -> DcResult<Option<DcCiTrainEta>> {
    guard(|| Ok(d::ci_train_eta(typical_ms, elapsed_ms).map(Into::into)))
}

/// THE MERGE QUEUE (`ciQueue`): one section per repository.
#[uniffi::export]
pub fn ci_page_queue(input: DcCiPageInput) -> DcResult<Vec<DcCiQueueRepo>> {
    guard(|| Ok(all(d::ci_queue(&input.into()))))
}

/// #EXP-2452: one tab's whole read in one call ([`DcCiPageSnapshot`]).
/// A screen that recomputes keeps a [`DcCiPageIndex`] instead: this crosses
/// every row on every call.
#[uniffi::export]
pub fn ci_page_snapshot(
    input: DcCiPageInput,
    tab: DcCiTab,
    filter: DcCiRunFilter,
    kinds: Option<Vec<DcCiRunKind>>,
    repository_id: Option<String>,
) -> DcResult<DcCiPageSnapshot> {
    guard(|| Ok(snapshot_of(&input.into(), tab, filter, kinds, repository_id)))
}

fn snapshot_of(
    input: &d::CiPageInput,
    tab: DcCiTab,
    filter: DcCiRunFilter,
    kinds: Option<Vec<DcCiRunKind>>,
    repository_id: Option<String>,
) -> DcCiPageSnapshot {
    let overview = tab == DcCiTab::Overview;
    DcCiPageSnapshot {
        tab_counts: d::ci_tab_counts(input).into(),
        repo_options: if overview { all(d::ci_repo_options(input)) } else { Vec::new() },
        runner_chip: if overview { d::ci_runner_chip(input).map(|(label, online)| DcCiRunnerChip { label, online }) } else { None },
        run_groups: if overview { all(d::ci_run_groups(input, &filter.into(), kinds_of(kinds).as_deref())) } else { Vec::new() },
        needs_you: if overview { all(d::ci_needs_you(input)) } else { Vec::new() },
        running_now: if overview { all(d::ci_running_now(input, repository_id.as_deref())) } else { Vec::new() },
        queue: if tab == DcCiTab::Train { all(d::ci_queue(input)) } else { Vec::new() },
        runner_rows: if tab == DcCiTab::Runners { all(d::ci_runner_rows(input)) } else { Vec::new() },
    }
}

/// #EXP-2452: the page's rows, held on the core's side of the boundary. A
/// screen keeps one per page and sends a table only when its rows changed
/// (`set_*`), the clock when it ticks; a recompute ([`Self::snapshot`]) then
/// crosses with the tab and the filter alone. Same answers as
/// [`ci_page_snapshot`] over the same rows.
#[derive(Debug, Default, uniffi::Object)]
pub struct DcCiPageIndex {
    input: Mutex<d::CiPageInput>,
}

impl DcCiPageIndex {
    fn with<T>(&self, f: impl FnOnce(&mut d::CiPageInput) -> T) -> T {
        // A panic while holding the lock is caught by `guard`; the rows stay usable.
        let mut input = self.input.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut input)
    }
}

#[uniffi::export]
impl DcCiPageIndex {
    /// An empty page (no rows, no viewer, no clock).
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn set_runs(&self, rows: Vec<DcCiPageRun>) {
        self.with(|input| input.runs = all(rows));
    }

    pub fn set_jobs(&self, rows: Vec<DcCiPageJob>) {
        self.with(|input| input.jobs = all(rows));
    }

    pub fn set_repos(&self, rows: Vec<DcCiPageRepo>) {
        self.with(|input| input.repos = all(rows));
    }

    pub fn set_pull_requests(&self, rows: Vec<DcCiPagePr>) {
        self.with(|input| input.pull_requests = all(rows));
    }

    pub fn set_sessions(&self, rows: Vec<DcCiPageSession>) {
        self.with(|input| input.sessions = all(rows));
    }

    pub fn set_runners(&self, rows: Vec<DcCiPageRunner>) {
        self.with(|input| input.runners = all(rows));
    }

    pub fn set_users(&self, rows: Vec<DcCiPageUser>) {
        self.with(|input| input.users = all(rows));
    }

    pub fn set_trains(&self, rows: Vec<DcCiPageTrain>) {
        self.with(|input| input.trains = all(rows));
    }

    pub fn set_train_events(&self, rows: Vec<DcCiPageTrainEvent>) {
        self.with(|input| input.train_events = all(rows));
    }

    /// The viewer and the clock (ISO `now`, the offset for Today / Yesterday).
    pub fn set_clock(&self, viewer_id: String, now: String, utc_offset_minutes: i64) {
        self.with(|input| {
            input.viewer_id = viewer_id;
            input.now = now;
            input.utc_offset_minutes = utc_offset_minutes;
        });
    }

    /// [`ci_page_snapshot`] over the rows held.
    pub fn snapshot(
        &self,
        tab: DcCiTab,
        filter: DcCiRunFilter,
        kinds: Option<Vec<DcCiRunKind>>,
        repository_id: Option<String>,
    ) -> DcResult<DcCiPageSnapshot> {
        guard(|| Ok(self.with(|input| snapshot_of(input, tab, filter, kinds, repository_id))))
    }
}

/// `ciRunContext`: the run page's context band.
#[uniffi::export]
pub fn ci_page_run_context(run: DcCiPageRun, input: DcCiPageInput) -> DcResult<DcCiRunContext> {
    guard(|| Ok(d::ci_run_context(&run.into(), &input.into()).into()))
}

/// The fixture's scenario (the specimens ×4 draw from it).
#[uniffi::export]
pub fn ci_page_scenario() -> DcResult<DcCiPageInput> {
    guard(|| Ok(d::scenario().into()))
}
