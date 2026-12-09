//! The CI page (`domain::ci_page`, ci-page.json): the overview (Needs you,
//! Running now, the finished runs by day), the merge queue, the runners.
//! Ports: iOS `CiPage` (+ `CiPageQueue`, `CiPageOverview`), Android `CiPage`.

use domain::ci_page as d;
use domain::ci_run::CiRunStatus;
use domain::nav_badges::CountBadgeTone;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::{guard, int, DcError, DcOption, DcResult};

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
            // #EXP-2580: the flake registry is not synced: the phones read
            // and lay it out themselves (ci-page.json FLAKY CHECKS).
            flakes: Vec::new(),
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
            flakes: _,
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

/// #EXP-2452: what a recompute asks the index: the tab and its filter, and
/// the clock (it ticks; the rows do not).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPageQuery {
    pub tab: DcCiTab,
    pub filter: DcCiRunFilter,
    pub kinds: Option<Vec<DcCiRunKind>>,
    /// Narrows Running now (the repository page).
    pub repository_id: Option<String>,
    /// ISO now.
    pub now: String,
    pub utc_offset_minutes: i64,
}

/// #EXP-2452: the page's rows, held on the core's side of the boundary. A
/// screen keeps one per page; a recompute ([`Self::snapshot`]) is ONE call
/// carrying the tab, the filter, the clock and a [`DcCiPagePatch`] of the
/// rows that changed since the last call (usually none or a few). Same
/// answers as [`ci_page_snapshot`] over the same rows.
#[derive(Debug, Default, uniffi::Object)]
pub struct DcCiPageIndex {
    held: Mutex<Held>,
}

/// The rows held, and per table its ids (a patch checks against them
/// without hashing the table).
#[derive(Debug, Default)]
struct Held {
    input: d::CiPageInput,
    keys: [HashSet<String>; 9],
}

macro_rules! table_patch {
    ($($(#[$doc:meta])* $name:ident: $row:ty;)*) => {$(
        $(#[$doc])*
        #[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
        pub struct $name {
            /// Every id in the table's new order: the table is `rows` + the
            /// held rows it names (`removed`, `at` empty). `None` = edits.
            pub order: Option<Vec<String>>,
            /// The ids that left the table.
            pub removed: Vec<String>,
            /// The new and the changed rows.
            pub rows: Vec<$row>,
            /// Per row: its index in the new table when it is new (ascending),
            /// -1 when it replaces the held row of its id in place.
            pub at: Vec<i64>,
        }
    )*};
}

table_patch! {
    /// One table's patch ([`DcCiPagePatch`]), `ci_runs`.
    DcCiRunsPatch: DcCiPageRun;
    /// `ci_jobs`.
    DcCiJobsPatch: DcCiPageJob;
    /// The repositories.
    DcCiReposPatch: DcCiPageRepo;
    /// The pull requests.
    DcCiPullRequestsPatch: DcCiPagePr;
    /// The PRs' root sessions.
    DcCiSessionsPatch: DcCiPageSession;
    /// The runner devices.
    DcCiRunnersPatch: DcCiPageRunner;
    /// The people a run names.
    DcCiUsersPatch: DcCiPageUser;
    /// The merge queue's runs.
    DcCiTrainsPatch: DcCiPageTrain;
    /// The merge queue's history.
    DcCiTrainEventsPatch: DcCiPageTrainEvent;
}

/// #EXP-2452: what changed since the index's last call; `None` = unchanged.
/// A patch that does not fit the rows held fails WHOLE with
/// [`DcError::Stale`] (nothing applied): the caller sends every table whole.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiPagePatch {
    pub viewer_id: Option<String>,
    pub runs: Option<DcCiRunsPatch>,
    pub jobs: Option<DcCiJobsPatch>,
    pub repos: Option<DcCiReposPatch>,
    pub pull_requests: Option<DcCiPullRequestsPatch>,
    pub sessions: Option<DcCiSessionsPatch>,
    pub runners: Option<DcCiRunnersPatch>,
    pub users: Option<DcCiUsersPatch>,
    pub trains: Option<DcCiTrainsPatch>,
    pub train_events: Option<DcCiTrainEventsPatch>,
}

/// A synced row: its primary key.
trait Keyed {
    fn key(&self) -> &str;
}

macro_rules! keyed {
    ($($t:ty),*) => { $(impl Keyed for $t { fn key(&self) -> &str { &self.id } })* };
}
keyed!(DcCiPageRun, DcCiPageJob, DcCiPageRepo, DcCiPagePr, DcCiPageSession, DcCiPageRunner, DcCiPageUser, DcCiPageTrain, DcCiPageTrainEvent);
keyed!(d::CiPageRun, d::CiPageJob, d::CiPageRepo, d::CiPagePr, d::CiPageSession, d::CiPageRunner, d::CiPageUser, d::CiPageTrain, d::CiPageTrainEvent);

/// One table's patch, unpacked.
struct Edit<D> {
    order: Option<Vec<String>>,
    removed: Vec<String>,
    rows: Vec<D>,
    at: Vec<i64>,
}

macro_rules! edit_of {
    ($($name:ident: $row:ty),*) => {$(
        impl From<$name> for Edit<$row> {
            fn from(p: $name) -> Self {
                Edit { order: p.order, removed: p.removed, rows: p.rows, at: p.at }
            }
        }
    )*};
}
edit_of!(
    DcCiRunsPatch: DcCiPageRun,
    DcCiJobsPatch: DcCiPageJob,
    DcCiReposPatch: DcCiPageRepo,
    DcCiPullRequestsPatch: DcCiPagePr,
    DcCiSessionsPatch: DcCiPageSession,
    DcCiRunnersPatch: DcCiPageRunner,
    DcCiUsersPatch: DcCiPageUser,
    DcCiTrainsPatch: DcCiPageTrain,
    DcCiTrainEventsPatch: DcCiPageTrainEvent
);

fn stale(what: impl std::fmt::Display) -> DcError {
    DcError::Stale { reason: format!("ci page index: {what}") }
}

impl<D: Keyed> Edit<D> {
    /// Whether this patch fits a table of `len` rows with the ids `held`
    /// (checked before anything applies).
    fn check(&self, len: usize, held: &HashSet<String>) -> DcResult<()> {
        let fresh: HashSet<&str> = self.rows.iter().map(Keyed::key).collect();
        if fresh.len() != self.rows.len() {
            return Err(stale("a row twice"));
        }
        if let Some(order) = &self.order {
            let mut seen = HashSet::with_capacity(order.len());
            if !self.removed.is_empty() || !self.at.is_empty() {
                return Err(stale("an order with edits"));
            }
            return match order.iter().find(|id| !seen.insert(id.as_str()) || !(fresh.contains(id.as_str()) || held.contains(id.as_str()))) {
                Some(id) => Err(stale(format_args!("no row {id}"))),
                None => Ok(()),
            };
        }
        if self.at.len() != self.rows.len() {
            return Err(stale("rows and indices differ"));
        }
        let removed: HashSet<&str> = self.removed.iter().map(String::as_str).collect();
        if removed.len() != self.removed.len() || self.removed.iter().any(|id| !held.contains(id.as_str())) {
            return Err(stale("a removed row it does not hold"));
        }
        let mut len = len - removed.len();
        let mut last = -1i64;
        for (row, &at) in self.rows.iter().zip(&self.at) {
            let id = row.key();
            if at < 0 {
                if !held.contains(id) || removed.contains(id) {
                    return Err(stale(format_args!("no row {id} to replace")));
                }
            } else {
                if held.contains(id) && !removed.contains(id) || at <= last || at as usize > len {
                    return Err(stale(format_args!("row {id} cannot go to {at}")));
                }
                last = at;
                len += 1;
            }
        }
        Ok(())
    }

    /// Applies a checked patch to `table` and its ids.
    fn apply<T: Keyed + From<D>>(self, table: &mut Vec<T>, held: &mut HashSet<String>) {
        if let Some(order) = self.order {
            let mut fresh: HashMap<String, T> = self.rows.into_iter().map(|row| (row.key().to_string(), T::from(row))).collect();
            let at: HashMap<String, usize> = table.iter().enumerate().map(|(i, row)| (row.key().to_string(), i)).collect();
            let mut rows: Vec<Option<T>> = std::mem::take(table).into_iter().map(Some).collect();
            *table = order
                .iter()
                .map(|id| fresh.remove(id).or_else(|| at.get(id).and_then(|&i| rows[i].take())).expect("checked"))
                .collect();
            *held = order.into_iter().collect();
            return;
        }
        if !self.removed.is_empty() {
            for id in &self.removed {
                held.remove(id);
            }
            let removed: HashSet<String> = self.removed.into_iter().collect();
            table.retain(|row| !removed.contains(row.key()));
        }
        let mut inserts = Vec::new();
        let mut replaced = Vec::new();
        for (row, at) in self.rows.into_iter().zip(self.at) {
            if at < 0 {
                replaced.push(T::from(row));
            } else {
                held.insert(row.key().to_string());
                inserts.push((at as usize, T::from(row)));
            }
        }
        // A sync changes a few rows: find each by a scan (no table hashing).
        for row in replaced {
            if let Some(slot) = table.iter_mut().find(|slot| slot.key() == row.key()) {
                *slot = row;
            }
        }
        for (at, row) in inserts {
            table.insert(at, row);
        }
    }
}

impl DcCiPageIndex {
    fn patch(held: &mut Held, patch: DcCiPagePatch) -> DcResult<()> {
        let DcCiPagePatch { viewer_id, runs, jobs, repos, pull_requests, sessions, runners, users, trains, train_events } = patch;
        let runs = runs.map(Edit::from);
        let jobs = jobs.map(Edit::from);
        let repos = repos.map(Edit::from);
        let pull_requests = pull_requests.map(Edit::from);
        let sessions = sessions.map(Edit::from);
        let runners = runners.map(Edit::from);
        let users = users.map(Edit::from);
        let trains = trains.map(Edit::from);
        let train_events = train_events.map(Edit::from);
        let Held { input, keys } = held;
        fn check<D: Keyed>(edit: &Option<Edit<D>>, len: usize, held: &HashSet<String>) -> DcResult<()> {
            edit.as_ref().map_or(Ok(()), |edit| edit.check(len, held))
        }
        check(&runs, input.runs.len(), &keys[0])?;
        check(&jobs, input.jobs.len(), &keys[1])?;
        check(&repos, input.repos.len(), &keys[2])?;
        check(&pull_requests, input.pull_requests.len(), &keys[3])?;
        check(&sessions, input.sessions.len(), &keys[4])?;
        check(&runners, input.runners.len(), &keys[5])?;
        check(&users, input.users.len(), &keys[6])?;
        check(&trains, input.trains.len(), &keys[7])?;
        check(&train_events, input.train_events.len(), &keys[8])?;
        if let Some(viewer_id) = viewer_id {
            input.viewer_id = viewer_id;
        }
        if let Some(edit) = runs {
            edit.apply(&mut input.runs, &mut keys[0]);
        }
        if let Some(edit) = jobs {
            edit.apply(&mut input.jobs, &mut keys[1]);
        }
        if let Some(edit) = repos {
            edit.apply(&mut input.repos, &mut keys[2]);
        }
        if let Some(edit) = pull_requests {
            edit.apply(&mut input.pull_requests, &mut keys[3]);
        }
        if let Some(edit) = sessions {
            edit.apply(&mut input.sessions, &mut keys[4]);
        }
        if let Some(edit) = runners {
            edit.apply(&mut input.runners, &mut keys[5]);
        }
        if let Some(edit) = users {
            edit.apply(&mut input.users, &mut keys[6]);
        }
        if let Some(edit) = trains {
            edit.apply(&mut input.trains, &mut keys[7]);
        }
        if let Some(edit) = train_events {
            edit.apply(&mut input.train_events, &mut keys[8]);
        }
        Ok(())
    }
}

#[uniffi::export]
impl DcCiPageIndex {
    /// An empty page (no rows, no viewer).
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// [`ci_page_snapshot`] over the rows held after `patch`, at `query`'s clock.
    pub fn snapshot(&self, query: DcCiPageQuery, patch: DcCiPagePatch) -> DcResult<DcCiPageSnapshot> {
        guard(|| {
            // A panic while holding the lock is caught by `guard`; the rows stay usable.
            let mut held = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Self::patch(&mut held, patch)?;
            let input = &mut held.input;
            input.now = query.now;
            input.utc_offset_minutes = query.utc_offset_minutes;
            Ok(snapshot_of(input, query.tab, query.filter, query.kinds, query.repository_id))
        })
    }

    /// #EXP-2665: [`ci_page_runs_snapshot`] over the rows held after
    /// `patch`, at `query`'s clock.
    pub fn runs(&self, query: DcCiRunsQuery, patch: DcCiPagePatch) -> DcResult<DcCiRunsSnapshot> {
        guard(|| {
            let mut held = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Self::patch(&mut held, patch)?;
            let input = &mut held.input;
            input.now = query.now;
            Ok(runs_snapshot_of(input, query.filter, query.repository_id))
        })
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

// ── #EXP-2665 THE RUNS LIST (GitHub Actions style) ───────────────────────

/// The runs list's Status picker (`CI_RUNS_STATUSES`, in order).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum DcCiRunsStatus {
    #[default]
    All,
    Running,
    Queued,
    Passed,
    Failed,
    Cancelled,
}

/// `CiRunsFilter`: `None` = all (repository, branch, event).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunsFilter {
    pub status: DcCiRunsStatus,
    pub repository_id: Option<String>,
    /// A run's ref.
    pub branch: Option<String>,
    /// `ciRunKind` (the old Merge queue tab is `Train`).
    pub event: Option<DcCiRunKind>,
}

/// One row of THE runs list: the list row plus its runs-list strings.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunsRow {
    pub row: DcCiRunListRow,
    /// Wide subtitle: `repo · ref · trigger · workflow`.
    pub detail: String,
    /// Phones: `repo · ref` (the age follows, drawn relative).
    pub phone_detail: String,
    /// The duration, else copy.runs.queued.
    pub meta: String,
}

/// The runs page's whole read in one call.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunsSnapshot {
    pub rows: Vec<DcCiRunsRow>,
    /// The Repository picker (empty on the repo page).
    pub repo_options: Vec<DcOption>,
    /// The Branch picker (of the fixed or picked repository).
    pub branch_options: Vec<DcOption>,
}

/// What [`DcCiPageIndex::runs`] asks.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCiRunsQuery {
    pub filter: DcCiRunsFilter,
    /// The repo page's one repository (no Repository picker).
    pub repository_id: Option<String>,
    /// ISO now.
    pub now: String,
}

impl From<DcCiRunsStatus> for d::CiRunsStatus {
    fn from(s: DcCiRunsStatus) -> Self {
        match s {
            DcCiRunsStatus::All => Self::All,
            DcCiRunsStatus::Running => Self::Running,
            DcCiRunsStatus::Queued => Self::Queued,
            DcCiRunsStatus::Passed => Self::Passed,
            DcCiRunsStatus::Failed => Self::Failed,
            DcCiRunsStatus::Cancelled => Self::Cancelled,
        }
    }
}

impl From<DcCiRunsFilter> for d::CiRunsFilter {
    fn from(f: DcCiRunsFilter) -> Self {
        let DcCiRunsFilter { status, repository_id, branch, event } = f;
        d::CiRunsFilter { status: status.into(), repository_id, branch, event: event.map(Into::into) }
    }
}

impl From<d::CiRunsRow> for DcCiRunsRow {
    fn from(r: d::CiRunsRow) -> Self {
        let d::CiRunsRow { row, detail, phone_detail, meta } = r;
        DcCiRunsRow { row: row.into(), detail, phone_detail, meta }
    }
}

fn runs_snapshot_of(input: &d::CiPageInput, filter: DcCiRunsFilter, repository_id: Option<String>) -> DcCiRunsSnapshot {
    let mut filter: d::CiRunsFilter = filter.into();
    if repository_id.is_some() {
        filter.repository_id = repository_id.clone();
    }
    DcCiRunsSnapshot {
        rows: all(d::ci_runs(input, &filter)),
        repo_options: if repository_id.is_some() { Vec::new() } else { all(d::ci_runs_repo_options(input)) },
        branch_options: all(d::ci_runs_branch_options(input, filter.repository_id.as_deref())),
    }
}

/// `ciRuns` (ci-page.json `runsCases`): THE runs list.
#[uniffi::export]
pub fn ci_page_runs(input: DcCiPageInput, filter: DcCiRunsFilter) -> DcResult<Vec<DcCiRunsRow>> {
    guard(|| Ok(all(d::ci_runs(&input.into(), &filter.into()))))
}

/// `ciRunsRepoOptions`: All repositories, then every repository with a run
/// in the window.
#[uniffi::export]
pub fn ci_page_runs_repo_options(input: DcCiPageInput) -> DcResult<Vec<DcOption>> {
    guard(|| Ok(all(d::ci_runs_repo_options(&input.into()))))
}

/// `ciRunsBranchOptions` (ci-page.json `branchCases`).
#[uniffi::export]
pub fn ci_page_runs_branch_options(input: DcCiPageInput, repository_id: Option<String>) -> DcResult<Vec<DcOption>> {
    guard(|| Ok(all(d::ci_runs_branch_options(&input.into(), repository_id.as_deref()))))
}

/// The runs page's rows and pickers in one call (`repository_id` = the repo
/// page's fixed repository). A screen that recomputes keeps a
/// [`DcCiPageIndex`] and calls [`DcCiPageIndex::runs`].
#[uniffi::export]
pub fn ci_page_runs_snapshot(input: DcCiPageInput, filter: DcCiRunsFilter, repository_id: Option<String>) -> DcResult<DcCiRunsSnapshot> {
    guard(|| Ok(runs_snapshot_of(&input.into(), filter, repository_id)))
}

/// `ciRunningJobs` (#EXP-2665, nav-badges.json destination `ci`,
/// `runningJobsCases`): the in-progress jobs of the pending runs, `muted`;
/// 0 = no badge.
#[uniffi::export]
pub fn ci_page_running_jobs(runs: Vec<DcCiPageRun>, jobs: Vec<DcCiPageJob>) -> DcResult<DcCountBadge> {
    guard(|| {
        let runs: Vec<d::CiPageRun> = all(runs);
        let jobs: Vec<d::CiPageJob> = all(jobs);
        let badge = d::ci_running_jobs(&runs, &jobs);
        Ok(DcCountBadge { count: int(badge.count), tone: "muted".into() })
    })
}
