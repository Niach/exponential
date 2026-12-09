//! #EXP-2172 — THE CI PAGE, the pure half ×4
//! (`packages/domain-contract/fixtures/ci-page.json`; TS reference
//! `packages/domain-contract/src/ci-page.ts`): one root row after Devices
//! across every member team. #EXP-2247: three tabs, OVERVIEW (NEEDS YOU
//! [`ci_needs_you`], RUNNING NOW [`ci_running_now`], then the finished runs
//! by day [`ci_run_groups`] under one filter bar with a Kind picker), MERGE
//! QUEUE ([`ci_queue`]) and RUNNERS; the run page's context
//! ([`ci_run_context`]) and the row's badge (= the Needs you rows). The statuses are ci-run.json
//! `runStatus`, the copy is read off the fixtures (one source).

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ci_run::{ci_run_status_of, runner_os_label, CiRunStatus};
use crate::merge_train::{ordinal, MERGE_TRAIN};

use crate::nav_badges::{CountBadgeTone, CountBadgeValue};
use crate::pr_checks::format_check_duration;

runtime_fixture! { const CI_PAGE_JSON = "ci-page.json"; }

/// ci-page.json as parsed once.
pub static CI_PAGE: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(CI_PAGE_JSON).expect("ci-page.json parses"));

/// ci-page.json `copy.<path>`.
pub fn copy(path: &str) -> &'static str {
    path.split('.').fold(&CI_PAGE["copy"], |value, key| &value[key]).as_str().unwrap_or_default()
}

/// ci-page.json `copy.<path>` when the fixture has it (a map lookup).
fn copy_opt(path: &str) -> Option<&'static str> {
    path.split('.').fold(&CI_PAGE["copy"], |value, key| &value[key]).as_str()
}

/// ci-page.json `testIds.<key>`.
pub fn test_id(key: &str) -> &'static str {
    CI_PAGE["testIds"][key].as_str().unwrap_or_default()
}

fn limit(key: &str) -> i64 {
    CI_PAGE["limits"][key].as_i64().unwrap_or_default()
}

// ── the input ────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiPageRun {
    pub id: String,
    pub repository_id: String,
    pub number: i64,
    pub name: String,
    #[serde(default)]
    pub sha: String,
    #[serde(default)]
    pub r#ref: Option<String>,
    #[serde(default)]
    pub trigger: String,
    pub state: String,
    #[serde(default)]
    pub pull_request_id: Option<String>,
    #[serde(default)]
    pub created_by_user_id: Option<String>,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub created_at: String,
    /// #EXP-2172 redesign: what the run is about (`ci_runs.title`).
    #[serde(default)]
    pub title: Option<String>,
    /// #EXP-2214: the merge queue run it tests (`ci_runs.merge_train_id`).
    #[serde(default)]
    pub merge_train_id: Option<String>,
}

/// A person a run names (its author), from the users shape.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiPageUser {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub image: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiPageJob {
    /// #EXP-2214: the Sent back row's Open log names a job.
    #[serde(default)]
    pub id: String,
    pub run_id: String,
    #[serde(default)]
    pub check: String,
    pub status: String,
    #[serde(default)]
    pub conclusion: Option<String>,
    #[serde(default)]
    pub runs_on: Vec<String>,
    #[serde(default)]
    pub runner_device_id: Option<String>,
    #[serde(default)]
    pub provider: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiPageRepo {
    pub id: String,
    pub full_name: String,
    /// #EXP-2214: a push to it is a release run (None = `main`).
    #[serde(default)]
    pub default_branch: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiPagePr {
    pub id: String,
    pub number: i64,
    pub title: String,
    pub repository_id: String,
    #[serde(default)]
    pub root_session_id: Option<String>,
    #[serde(default)]
    pub base: String,
    /// #EXP-2214: open | draft | merged | closed.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub merge_state: Option<String>,
    /// What a `checks` PR waits for (merge-train.json `mergeWait`).
    #[serde(default)]
    pub merge_wait: Option<String>,
    /// person | bounces | timeout | no_checks | conflict.
    #[serde(default)]
    pub merge_hold: Option<String>,
    #[serde(default)]
    pub merge_now: bool,
    #[serde(default)]
    pub merge_attempts: i64,
    #[serde(default)]
    pub merge_position: Option<i64>,
    #[serde(default)]
    pub merge_train_id: Option<String>,
}

/// #EXP-2214: one merge queue run (`merge_trains`, the synced columns).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiPageTrain {
    pub id: String,
    pub repository_id: String,
    #[serde(default)]
    pub base: String,
    #[serde(default)]
    pub base_sha: Option<String>,
    /// PR ids per unit (a stack bottom first).
    #[serde(default)]
    pub units: Vec<Vec<String>>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub attempt: i64,
    #[serde(default)]
    pub bisect_of: Option<String>,
    /// The bisect halves still to test after it.
    #[serde(default)]
    pub pending: Vec<Vec<Vec<String>>>,
    #[serde(default)]
    pub untested: bool,
    #[serde(default)]
    pub tested_sha: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub finished_at: Option<String>,
}

/// #EXP-2214: one row of the queue's history (`merge_train_events`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiPageTrainEvent {
    pub id: String,
    pub repository_id: String,
    pub pull_request_id: String,
    #[serde(default)]
    pub merge_train_id: Option<String>,
    /// landed | failing | conflict | held | merge_now | resumed.
    pub kind: String,
    #[serde(default)]
    pub base: String,
    #[serde(default)]
    pub attempt: i64,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub checks: Vec<String>,
    #[serde(default)]
    pub ci_job_id: Option<String>,
    #[serde(default)]
    pub job_url: Option<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub sha: Option<String>,
    #[serde(default)]
    pub by_user_id: Option<String>,
    #[serde(default)]
    pub created_at: String,
}

/// A session row: its starter.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiPageSession {
    pub id: String,
    pub user_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiPageRunner {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub slots: i64,
    #[serde(default)]
    pub last_seen_at: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiPageInput {
    #[serde(default)]
    pub runs: Vec<CiPageRun>,
    #[serde(default)]
    pub jobs: Vec<CiPageJob>,
    #[serde(default)]
    pub repos: Vec<CiPageRepo>,
    #[serde(default)]
    pub pull_requests: Vec<CiPagePr>,
    #[serde(default)]
    pub sessions: Vec<CiPageSession>,
    #[serde(default)]
    pub runners: Vec<CiPageRunner>,
    #[serde(default)]
    pub users: Vec<CiPageUser>,
    /// #EXP-2214: the merge queue's runs and history.
    #[serde(default)]
    pub trains: Vec<CiPageTrain>,
    #[serde(default)]
    pub train_events: Vec<CiPageTrainEvent>,
    #[serde(default)]
    pub viewer_id: String,
    #[serde(default)]
    pub now: String,
    /// The viewer's clock offset from UTC in minutes (Today / Yesterday).
    #[serde(default)]
    pub utc_offset_minutes: i64,
    /// #EXP-2580: the flake registry (`ci_flakes`, read on open; absent = none).
    #[serde(default)]
    pub flakes: Vec<CiPageFlake>,
}

/// #EXP-2580: one registry row: a train check that passed on its retry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiPageFlake {
    pub repository_id: String,
    pub name: String,
    pub flakes: i64,
    pub last_seen_at: String,
}

fn ms_of(value: Option<&str>) -> Option<i64> {
    value.filter(|v| !v.is_empty()).and_then(crate::instant::parse_instant)
}

/// A run's source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CiSource {
    Exponential,
    Github,
}

impl CiSource {
    pub fn id(self) -> &'static str {
        match self {
            Self::Exponential => "exponential",
            Self::Github => "github",
        }
    }
}

/// `ciSource`: anything but `github` is ours.
pub fn ci_source(provider: &str) -> CiSource {
    if provider == "github" {
        CiSource::Github
    } else {
        CiSource::Exponential
    }
}

/// The status filter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CiFilter {
    #[default]
    All,
    Running,
    Failed,
    Mine,
}

impl CiFilter {
    pub fn id(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Running => "running",
            Self::Failed => "failed",
            Self::Mine => "mine",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "running" => Self::Running,
            "failed" => Self::Failed,
            "mine" => Self::Mine,
            _ => Self::All,
        }
    }
}

/// The page's tab (#EXP-2247: the overview opens first).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CiTab {
    #[default]
    Overview,
    Train,
    Runners,
}

/// `CI_TABS`: the tab order.
pub const CI_TABS: [CiTab; 3] = [CiTab::Overview, CiTab::Train, CiTab::Runners];

impl CiTab {
    pub fn id(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Train => "train",
            Self::Runners => "runners",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        CI_TABS.into_iter().find(|tab| tab.id() == value)
    }

    /// copy.tabs, phones copy.phoneTabs.
    pub fn label(self, phone: bool) -> &'static str {
        copy(&format!("{}.{}", if phone { "phoneTabs" } else { "tabs" }, self.id()))
    }
}

/// #EXP-2214: what a run is for (`ciRunKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CiRunKind {
    Train,
    PullRequest,
    Release,
    Branch,
}

impl CiRunKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Train => "train",
            Self::PullRequest => "pull_request",
            Self::Release => "release",
            Self::Branch => "branch",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Train, Self::PullRequest, Self::Release, Self::Branch].into_iter().find(|kind| kind.id() == value)
    }
}

/// #EXP-2247 `CI_KIND_FILTERS`: the overview's Kind picker (`None` = `all`,
/// every kind), in order.
pub const CI_KIND_FILTERS: [Option<CiRunKind>; 5] =
    [None, Some(CiRunKind::PullRequest), Some(CiRunKind::Train), Some(CiRunKind::Release), Some(CiRunKind::Branch)];

/// A Kind filter's id (`all` for None).
pub fn kind_filter_id(kind: Option<CiRunKind>) -> &'static str {
    kind.map(CiRunKind::id).unwrap_or("all")
}

/// copy.kindFilters[id].
pub fn kind_filter_label(kind: Option<CiRunKind>) -> &'static str {
    copy(&format!("kindFilters.{}", kind_filter_id(kind)))
}

/// `ciRunKind` (ci-page.json `kindCases`): a merge queue run (its trigger,
/// its train, an `exp-train/` ref); a pull request's (its PR, or the
/// pull_request trigger); a RELEASE run (a tag, a manual or scheduled run, a
/// push to the repository's default branch, `main` when unknown); anything
/// else is a BRANCH run.
pub fn ci_run_kind(run: &CiPageRun, repos: &[CiPageRepo]) -> CiRunKind {
    ci_run_kind_of(
        CiRunKindParts {
            trigger: &run.trigger,
            r#ref: run.r#ref.as_deref(),
            pull_request_id: run.pull_request_id.as_deref(),
            merge_train_id: run.merge_train_id.as_deref(),
            repository_id: &run.repository_id,
        },
        repos,
    )
}

/// What [`ci_run_kind`] reads of a run: a synced row's kind without
/// building its [`CiPageRun`] (#EXP-2658).
#[derive(Clone, Copy)]
pub struct CiRunKindParts<'a> {
    pub trigger: &'a str,
    pub r#ref: Option<&'a str>,
    pub pull_request_id: Option<&'a str>,
    pub merge_train_id: Option<&'a str>,
    pub repository_id: &'a str,
}

pub fn ci_run_kind_of(run: CiRunKindParts<'_>, repos: &[CiPageRepo]) -> CiRunKind {
    if run.trigger == "merge_train" || run.merge_train_id.is_some() || run.r#ref.unwrap_or_default().starts_with("exp-train/") {
        return CiRunKind::Train;
    }
    if run.pull_request_id.is_some() || run.trigger == "pull_request" {
        return CiRunKind::PullRequest;
    }
    if matches!(run.trigger, "tag" | "manual" | "schedule") {
        return CiRunKind::Release;
    }
    let branch = repos.iter().find(|repo| repo.id == run.repository_id).and_then(|repo| repo.default_branch.as_deref()).unwrap_or("main");
    if run.trigger == "push" && run.r#ref == Some(branch) { CiRunKind::Release } else { CiRunKind::Branch }
}

/// The Runs tab's filter (`None` = All).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiRunFilter {
    pub status: CiFilter,
    #[serde(default)]
    pub repository_id: Option<String>,
    #[serde(default)]
    pub source: Option<CiSource>,
}

impl CiRunFilter {
    /// Anything but All, All repositories, Every source.
    pub fn filtered(&self) -> bool {
        self.status != CiFilter::All || self.repository_id.is_some() || self.source.is_some()
    }
}

fn run_at(run: &CiPageRun) -> i64 {
    ms_of(run.started_at.as_deref()).or_else(|| ms_of(Some(&run.created_at))).unwrap_or(0)
}

/// Newest first; ties by id.
fn newest_first(runs: &[CiPageRun]) -> Vec<&CiPageRun> {
    let mut sorted: Vec<&CiPageRun> = runs.iter().collect();
    sorted.sort_by(|a, b| run_at(b).cmp(&run_at(a)).then_with(|| a.id.cmp(&b.id)));
    sorted
}

/// #EXP-2441: every run's jobs (status, conclusion) in their order, from ONE
/// pass over the jobs. A run's status scanned every job of every run
/// (O(runs × jobs): ~1,600 × ~42,000 on a large account, a third of a
/// second per CI page render).
struct JobIndex<'a>(HashMap<&'a str, Vec<(&'a str, Option<&'a str>)>>);

impl<'a> JobIndex<'a> {
    fn new(jobs: &'a [CiPageJob]) -> Self {
        let mut index: HashMap<&str, Vec<(&str, Option<&str>)>> = HashMap::new();
        for job in jobs {
            index.entry(job.run_id.as_str()).or_default().push((job.status.as_str(), job.conclusion.as_deref()));
        }
        Self(index)
    }

    fn status(&self, run: &CiPageRun) -> CiRunStatus {
        ci_run_status_of(&run.state, self.0.get(run.id.as_str()).map(Vec::as_slice).unwrap_or(&[]))
    }
}

/// ci-page.json `statusTones`: THE status table (glyph, tone); running is
/// the one blue (`info`) mark.
pub fn status_tone(status: CiRunStatus) -> (&'static str, &'static str) {
    let entry = &CI_PAGE["statusTones"][status.id()];
    (entry["glyph"].as_str().unwrap_or_default(), entry["tone"].as_str().unwrap_or_default())
}

/// `mine`: the viewer started the run, or its pull request's chat is theirs.
pub fn ci_is_mine(run: &CiPageRun, viewer_id: &str, pull_requests: &[CiPagePr], sessions: &[CiPageSession]) -> bool {
    if run.created_by_user_id.as_deref() == Some(viewer_id) {
        return true;
    }
    let Some(pr_id) = run.pull_request_id.as_deref() else { return false };
    let Some(root) = pull_requests.iter().find(|pr| pr.id == pr_id).and_then(|pr| pr.root_session_id.as_deref()) else { return false };
    sessions.iter().any(|session| session.id == root && session.user_id == viewer_id)
}

/// One row of the Runs tab (both form factors' strings).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiRunListRow {
    pub id: String,
    pub status: &'static str,
    pub status_label: String,
    pub glyph: &'static str,
    pub tone: &'static str,
    /// The commit / PR line, else the merge train batch, else the pipeline.
    pub title: String,
    /// `name #n`.
    pub workflow: String,
    pub repository_id: String,
    pub repository: String,
    /// The repository's own name (after the owner).
    pub repo: String,
    pub r#ref: String,
    pub sha: String,
    pub trigger: String,
    pub source: &'static str,
    pub source_label: String,
    pub source_icon: &'static str,
    pub duration: Option<String>,
    /// When it started, else when it was queued.
    pub at: String,
    pub author: Option<CiPageUser>,
    /// #EXP-2247: what it is for (`ci_run_kind`).
    pub kind: CiRunKind,
    /// Its pull request's `#n`, else None.
    pub identifier: Option<String>,
    /// #EXP-2247 wide: `#n · repo · kind · workflow` (`#n` only for a known
    /// PR; the kind is copy.kindWords[kind], a branch run's own ref).
    pub subtitle: String,
    /// #EXP-2247 phones: `#n · repo · duration` (else copy.waitingForRunner);
    /// phones draw no trailing meta.
    pub phone_subtitle: String,
}

/// A day's section of the overview's finished runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiRunGroup {
    /// The local day `yyyy-mm-dd`.
    pub id: String,
    pub title: String,
    pub rows: Vec<CiRunListRow>,
}

fn trigger_text(run: &CiPageRun, pull_requests: &[CiPagePr]) -> String {
    if run.trigger == "pull_request" {
        if let Some(pr) = run.pull_request_id.as_deref().and_then(|id| pull_requests.iter().find(|pr| pr.id == id)) {
            return copy("pullRequest").replace("{number}", &pr.number.to_string());
        }
    }
    match CI_PAGE["copy"]["triggers"][&run.trigger].as_str() {
        Some(text) => text.to_string(),
        None => run.trigger.clone(),
    }
}

/// A repository's full name (copy.unknownRepository while not synced).
pub fn repo_name(repos: &[CiPageRepo], id: &str) -> String {
    repos.iter().find(|repo| repo.id == id).map(|repo| repo.full_name.clone()).unwrap_or_else(|| copy("unknownRepository").to_string())
}

fn numbers_text(numbers: &[i64]) -> String {
    numbers.iter().map(|n| format!("#{n}")).collect::<Vec<_>>().join(", ")
}

/// A merge queue run is its batch: `Testing #a, #b together` (#EXP-2214:
/// its train's units, else, running, the repo's testing PRs).
fn batch_title(run: &CiPageRun, input: &CiPageInput) -> Option<String> {
    let pull_requests = &input.pull_requests;
    if let Some(train) = run.merge_train_id.as_deref().and_then(|id| input.trains.iter().find(|t| t.id == id)) {
        let numbers: Vec<i64> =
            train.units.iter().flatten().filter_map(|id| pull_requests.iter().find(|pr| &pr.id == id).map(|pr| pr.number)).collect();
        if numbers.len() == 1 {
            return Some(copy("batchOne").replace("{number}", &format!("#{}", numbers[0])));
        }
        if numbers.len() > 1 {
            return Some(copy("batchTitle").replace("{numbers}", &numbers_text(&numbers)));
        }
    }
    if run.trigger != "merge_train" || run.state != "pending" {
        return None;
    }
    let mut members: Vec<i64> = pull_requests
        .iter()
        .filter(|pr| pr.repository_id == run.repository_id && pr.merge_state.as_deref() == Some("testing"))
        .map(|pr| pr.number)
        .collect();
    members.sort();
    if members.is_empty() {
        return None;
    }
    Some(copy("batchTitle").replace("{numbers}", &numbers_text(&members)))
}

/// #EXP-2247: a finished merge queue run's title, `Merge queue: #a, #b` over
/// its train's PRs; None for an unknown train.
fn queue_run_title(run: &CiPageRun, input: &CiPageInput) -> Option<String> {
    let train = run.merge_train_id.as_deref().and_then(|id| input.trains.iter().find(|t| t.id == id))?;
    let numbers: Vec<i64> =
        train.units.iter().flatten().filter_map(|id| input.pull_requests.iter().find(|pr| &pr.id == id).map(|pr| pr.number)).collect();
    (!numbers.is_empty()).then(|| copy("queueRun").replace("{numbers}", &numbers_text(&numbers)))
}

/// `ciRunRow`: one row of the list.
pub fn ci_run_row(run: &CiPageRun, input: &CiPageInput) -> CiRunListRow {
    run_row(run, input, &JobIndex::new(&input.jobs))
}

fn run_row(run: &CiPageRun, input: &CiPageInput, jobs: &JobIndex) -> CiRunListRow {
    run_row_of(run, input, jobs.status(run))
}

/// #EXP-2665: a row whose status the caller already knows (its own jobs
/// index), never a scan of every job.
fn run_row_of(run: &CiPageRun, input: &CiPageInput, status: CiRunStatus) -> CiRunListRow {
    let at = ms_of(Some(&input.now)).unwrap_or(0);
    let source = ci_source(&run.provider);
    let started = ms_of(run.started_at.as_deref());
    let repository = repo_name(&input.repos, &run.repository_id);
    let repo = repository.rsplit('/').next().unwrap_or(&repository).to_string();
    let r#ref = run.r#ref.clone().unwrap_or_else(|| crate::repo_ci::copy("runs.noRef").to_string());
    let sha: String = run.sha.chars().take(7).collect();
    let workflow = format!("{} #{}", run.name, run.number);
    let trigger = trigger_text(run, &input.pull_requests);
    let pr = run.pull_request_id.as_deref().and_then(|id| input.pull_requests.iter().find(|pr| pr.id == id));
    let duration = started.map(|started| format_check_duration(ms_of(run.completed_at.as_deref()).unwrap_or(at) - started));
    let (glyph, tone) = status_tone(status);
    let kind = ci_run_kind(run, &input.repos);
    let live = matches!(status, CiRunStatus::Running | CiRunStatus::Queued);
    let identifier = pr.map(|pr| format!("#{}", pr.number));
    let kind_word = if kind == CiRunKind::Branch { r#ref.clone() } else { copy(&format!("kindWords.{}", kind.id())).to_string() };
    // #EXP-2214: a tag run reads as its tag (`ios-v0.14.150`); #EXP-2247: a
    // FINISHED merge queue run reads `Merge queue: #a, #b` (copy.queueRun).
    let title = (run.trigger == "tag").then(|| run.r#ref.clone().filter(|r| !r.is_empty())).flatten()
        .or_else(|| run.title.clone())
        .or_else(|| if live { batch_title(run, input) } else { queue_run_title(run, input) })
        .or_else(|| pr.map(|pr| pr.title.clone()))
        .unwrap_or_else(|| run.name.clone());
    let subtitle = identifier.iter().cloned().chain([repo.clone(), kind_word, workflow.clone()]).collect::<Vec<_>>().join(" · ");
    let phone_subtitle = identifier
        .iter()
        .cloned()
        .chain([repo.clone(), duration.clone().unwrap_or_else(|| copy("waitingForRunner").to_string())])
        .collect::<Vec<_>>()
        .join(" · ");
    CiRunListRow {
        id: run.id.clone(),
        status: status.id(),
        status_label: crate::repo_ci::copy(&format!("status.{}", status.id())).to_string(),
        glyph,
        tone,
        title,
        subtitle,
        phone_subtitle,
        kind,
        identifier,
        workflow,
        repository_id: run.repository_id.clone(),
        repository,
        repo,
        r#ref,
        sha,
        trigger,
        source: source.id(),
        source_label: copy(&format!("sources.{}", source.id())).to_string(),
        source_icon: if source == CiSource::Github { "github" } else { "brand-exponential" },
        duration,
        at: run.started_at.clone().unwrap_or_else(|| run.created_at.clone()),
        author: run.created_by_user_id.as_deref().and_then(|id| input.users.iter().find(|user| user.id == id).cloned()),
    }
}

/// `ciRunList`: every run of the filter (#EXP-2214: of `kinds` when
/// given), newest first, at most `limits.runs`.
pub fn ci_run_list(input: &CiPageInput, filter: &CiRunFilter, kinds: Option<&[CiRunKind]>) -> Vec<CiRunListRow> {
    let max = limit("runs").max(0) as usize;
    let jobs = JobIndex::new(&input.jobs);
    let mut rows = Vec::new();
    for run in newest_first(&input.runs) {
        if kinds.is_some_and(|kinds| !kinds.contains(&ci_run_kind(run, &input.repos))) {
            continue;
        }
        let status = jobs.status(run);
        let source = ci_source(&run.provider);
        if filter.repository_id.as_deref().is_some_and(|id| id != run.repository_id) {
            continue;
        }
        if filter.source.is_some_and(|wanted| wanted != source) {
            continue;
        }
        let keep = match filter.status {
            CiFilter::All => true,
            CiFilter::Running => matches!(status, CiRunStatus::Running | CiRunStatus::Queued),
            CiFilter::Failed => status == CiRunStatus::Failed,
            CiFilter::Mine => ci_is_mine(run, &input.viewer_id, &input.pull_requests, &input.sessions),
        };
        if !keep {
            continue;
        }
        rows.push(run_row(run, input, &jobs));
        if rows.len() >= max {
            break;
        }
    }
    rows
}

/// The local day of an instant, `yyyy-mm-dd`, at the viewer's offset.
fn local_day(ms: i64, offset_minutes: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms + offset_minutes * 60_000)
        .map(|at| at.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// `ciDayTitle`: Today, Yesterday, else `27 Nov` (+ the year when not this year's).
pub fn ci_day_title(day: &str, now: &str, offset_minutes: i64) -> String {
    let now_ms = ms_of(Some(now)).unwrap_or(0);
    let today = local_day(now_ms, offset_minutes);
    if day == today {
        return copy("today").to_string();
    }
    if day == local_day(now_ms - 86_400_000, offset_minutes) {
        return copy("yesterday").to_string();
    }
    let mut parts = day.split('-');
    let (y, m, d) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let month = m.parse::<usize>().ok().and_then(|m| CI_PAGE["copy"]["months"][m.saturating_sub(1)].as_str()).unwrap_or_default();
    let label = format!("{} {month}", d.parse::<i64>().unwrap_or_default());
    if today.starts_with(y) { label } else { format!("{label} {y}") }
}

/// `ciRunGroups` (#EXP-2247): the overview's history: the FINISHED runs of
/// the filter (the live ones are Running now), one section per local day,
/// newest first.
pub fn ci_run_groups(input: &CiPageInput, filter: &CiRunFilter, kinds: Option<&[CiRunKind]>) -> Vec<CiRunGroup> {
    let rows = ci_run_list(input, filter, kinds);
    let live = |row: &CiRunListRow| row.status == "running" || row.status == "queued";
    let mut groups: Vec<CiRunGroup> = Vec::new();
    for row in rows {
        if live(&row) {
            continue;
        }
        let day = local_day(ms_of(Some(&row.at)).unwrap_or(0), input.utc_offset_minutes);
        match groups.last_mut() {
            Some(last) if last.id == day => last.rows.push(row),
            _ => groups.push(CiRunGroup { title: ci_day_title(&day, &input.now, input.utc_offset_minutes), id: day, rows: vec![row] }),
        }
    }
    groups
}

/// A pick's option.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiOption {
    pub label: String,
    pub value: String,
}

/// `ciRepoOptions`: All repositories, then every repository with a run, by name.
pub fn ci_repo_options(input: &CiPageInput) -> Vec<CiOption> {
    let mut ids: Vec<&str> = Vec::new();
    for run in &input.runs {
        if !ids.contains(&run.repository_id.as_str()) {
            ids.push(&run.repository_id);
        }
    }
    let mut named: Vec<CiOption> = ids.into_iter().map(|id| CiOption { label: repo_name(&input.repos, id), value: id.to_string() }).collect();
    named.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.value.cmp(&b.value)));
    let mut out = vec![CiOption { label: copy("repositories.all").to_string(), value: "all".into() }];
    out.extend(named);
    out
}

fn online(runner: &CiPageRunner, now: i64) -> bool {
    ms_of(runner.last_seen_at.as_deref()).is_some_and(|seen| now - seen < limit("runnerOnlineMs"))
}

/// `ciRunnerChip`: the toolbar's `{online} of {total} runners` (it opens
/// the Runners tab), online = a green dot. None without runners.
pub fn ci_runner_chip(input: &CiPageInput) -> Option<(String, bool)> {
    if input.runners.is_empty() {
        return None;
    }
    let at = ms_of(Some(&input.now)).unwrap_or(0);
    let count = input.runners.iter().filter(|runner| online(runner, at)).count();
    Some((copy("runnerChip").replace("{online}", &count.to_string()).replace("{total}", &input.runners.len().to_string()), count > 0))
}

// ── #EXP-2247 OVERVIEW: NEEDS YOU + RUNNING NOW ─────────────────────────

const STATUS_RANK: [CiRunStatus; 5] = [CiRunStatus::Failed, CiRunStatus::Running, CiRunStatus::Queued, CiRunStatus::Passed, CiRunStatus::Cancelled];

/// The first status of [`STATUS_RANK`] present (none = queued).
fn rolled_up(statuses: &[CiRunStatus]) -> CiRunStatus {
    STATUS_RANK.into_iter().find(|status| statuses.contains(status)).unwrap_or(CiRunStatus::Queued)
}

/// One Needs you row: a thing waiting on the viewer, with its one action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiNeedsRow {
    /// `pr.<id>` | `run.<id>`.
    pub id: String,
    pub pull_request_id: Option<String>,
    /// The run a press opens; None = the press opens the PR.
    pub run_id: Option<String>,
    pub title: String,
    /// Wide: `#n · repo · what happened`.
    pub subtitle: String,
    /// Phones: `#n · what happened`.
    pub phone_subtitle: String,
    pub glyph: &'static str,
    pub tone: &'static str,
    /// `open-log` | `resume` | None.
    pub action: Option<&'static str>,
    pub job_id: Option<String>,
    pub url: Option<String>,
    /// When it happened (the order).
    pub at: String,
}

fn is_failing_job(job: &CiPageJob) -> bool {
    crate::pr_checks::is_failing(&job.status, job.conclusion.as_deref())
}

/// NEEDS YOU (`ciNeedsYou`, ci-page.json `needsCases`; the TS doc comment is
/// the rule): the viewer's open PRs sent back with a conflict, held by the
/// limits (Resume), failing (Open log), then every release pipeline whose
/// newest run failed; newest first, ties by id.
pub fn ci_needs_you(input: &CiPageInput) -> Vec<CiNeedsRow> {
    let mut jobs_of: HashMap<&str, Vec<&CiPageJob>> = HashMap::new();
    for job in &input.jobs {
        jobs_of.entry(job.run_id.as_str()).or_default().push(job);
    }
    let no_jobs: Vec<&CiPageJob> = Vec::new();
    let run_jobs = |run: &CiPageRun| jobs_of.get(run.id.as_str()).unwrap_or(&no_jobs);
    let status = |run: &CiPageRun| {
        let jobs: Vec<(&str, Option<&str>)> = run_jobs(run).iter().map(|job| (job.status.as_str(), job.conclusion.as_deref())).collect();
        ci_run_status_of(&run.state, &jobs)
    };
    let failed_jobs = |run: &CiPageRun| -> Vec<&CiPageJob> { run_jobs(run).iter().copied().filter(|job| is_failing_job(job)).collect() };
    let short = |id: &str| {
        let name = repo_name(&input.repos, id);
        name.rsplit('/').next().unwrap_or(&name).to_string()
    };
    let failed_in = |checks: &[String]| copy("queue.failedIn").replace("{checks}", &list_of(checks, 2));
    let line = |parts: &[&str]| parts.iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join(" · ");
    let event_at = |e: &CiPageTrainEvent| ms_of(Some(&e.created_at)).unwrap_or(0);
    let runs = newest_first(&input.runs);
    let mine_roots: HashSet<&str> =
        input.sessions.iter().filter(|session| session.user_id == input.viewer_id).map(|session| session.id.as_str()).collect();
    let mut rows: Vec<CiNeedsRow> = Vec::new();
    for pr in &input.pull_requests {
        if pr.state != "open" && pr.state != "draft" {
            continue;
        }
        if matches!(pr.merge_state.as_deref(), Some("queued" | "testing")) {
            continue;
        }
        if !pr.root_session_id.as_deref().is_some_and(|root| mine_roots.contains(root)) {
            continue;
        }
        let ident = format!("#{}", pr.number);
        let repo = short(&pr.repository_id);
        let mut events: Vec<&CiPageTrainEvent> = input.train_events.iter().filter(|e| e.pull_request_id == pr.id).collect();
        events.sort_by(|a, b| event_at(b).cmp(&event_at(a)).then_with(|| a.id.cmp(&b.id)));
        let row = |what: &str,
                   run_id: Option<String>,
                   glyph: &'static str,
                   tone: &'static str,
                   action: Option<&'static str>,
                   job_id: Option<String>,
                   url: Option<String>,
                   at: String| CiNeedsRow {
            id: format!("pr.{}", pr.id),
            pull_request_id: Some(pr.id.clone()),
            run_id,
            title: pr.title.clone(),
            subtitle: line(&[&ident, &repo, what]),
            phone_subtitle: line(&[&ident, what]),
            glyph,
            tone,
            action,
            job_id,
            url,
            at,
        };
        let state = pr.merge_state.as_deref();
        if state == Some("conflict") {
            let event = events.iter().find(|e| e.kind == "conflict");
            let what = match event {
                Some(e) if !e.files.is_empty() => copy("queue.conflictIn").replace("{files}", &list_of(&file_names(&e.files), 2)),
                _ => copy("queue.waits.conflict").to_string(),
            };
            rows.push(row(&what, None, "pr-conflict", "danger", None, None, None, event.map(|e| e.created_at.clone()).unwrap_or_default()));
            continue;
        }
        if state == Some("held") && pr.merge_hold.as_deref().is_some_and(|hold| hold != "person") {
            let hold = pr.merge_hold.as_deref().unwrap_or("person");
            let what = copy_opt(&format!("queue.holds.{hold}")).unwrap_or(copy("queue.holds.person"));
            let event = events.iter().find(|e| e.kind == "held");
            rows.push(row(what, None, "pr-hold", "warning", Some("resume"), None, None, event.map(|e| e.created_at.clone()).unwrap_or_default()));
            continue;
        }
        if state == Some("failing") {
            if let Some(event) = events.iter().find(|e| e.kind == "failing") {
                let job = event.ci_job_id.as_deref().and_then(|id| input.jobs.iter().find(|job| job.id == id));
                let log = job.is_some() || event.job_url.is_some();
                let what = if event.checks.is_empty() { copy("queue.waits.failing").to_string() } else { failed_in(&event.checks) };
                rows.push(row(
                    &what,
                    job.map(|job| job.run_id.clone()),
                    "ci-failed",
                    "danger",
                    log.then_some("open-log"),
                    job.map(|job| job.id.clone()),
                    if log && job.is_none() { event.job_url.clone() } else { None },
                    event.created_at.clone(),
                ));
                continue;
            }
        }
        let mut names: Vec<&str> = Vec::new();
        let mut red: Option<&CiPageRun> = None;
        for run in &runs {
            if run.pull_request_id.as_deref() != Some(pr.id.as_str()) || names.contains(&run.name.as_str()) {
                continue;
            }
            names.push(&run.name);
            if red.is_none() && status(run) == CiRunStatus::Failed {
                red = Some(run);
            }
        }
        let Some(red) = red else { continue };
        let jobs = failed_jobs(red);
        let what = if jobs.is_empty() {
            crate::repo_ci::copy("status.failed").to_string()
        } else {
            failed_in(&jobs.iter().map(|job| job.check.clone()).collect::<Vec<_>>())
        };
        rows.push(row(
            &what,
            Some(red.id.clone()),
            "ci-failed",
            "danger",
            (!jobs.is_empty()).then_some("open-log"),
            jobs.first().map(|job| job.id.clone()),
            None,
            red.completed_at.clone().or_else(|| red.started_at.clone()).unwrap_or_else(|| red.created_at.clone()),
        ));
    }
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    for run in &runs {
        if ci_run_kind(run, &input.repos) != CiRunKind::Release {
            continue;
        }
        if !seen.insert((run.repository_id.as_str(), run.name.as_str())) {
            continue;
        }
        if status(run) != CiRunStatus::Failed {
            continue;
        }
        let jobs = failed_jobs(run);
        let what = if jobs.is_empty() {
            crate::repo_ci::copy("status.failed").to_string()
        } else {
            failed_in(&jobs.iter().map(|job| job.check.clone()).collect::<Vec<_>>())
        };
        let repo = short(&run.repository_id);
        rows.push(CiNeedsRow {
            id: format!("run.{}", run.id),
            pull_request_id: None,
            run_id: Some(run.id.clone()),
            title: (run.trigger == "tag")
                .then(|| run.r#ref.clone().filter(|r| !r.is_empty()))
                .flatten()
                .or_else(|| run.title.clone())
                .unwrap_or_else(|| run.name.clone()),
            subtitle: line(&[&repo, copy("kindWords.release"), &what]),
            phone_subtitle: line(&[&repo, &what]),
            glyph: "ci-failed",
            tone: "danger",
            action: (!jobs.is_empty()).then_some("open-log"),
            job_id: jobs.first().map(|job| job.id.clone()),
            url: None,
            at: run.completed_at.clone().or_else(|| run.started_at.clone()).unwrap_or_else(|| run.created_at.clone()),
        });
    }
    rows.sort_by(|a, b| ms_of(Some(&b.at)).unwrap_or(0).cmp(&ms_of(Some(&a.at)).unwrap_or(0)).then_with(|| a.id.cmp(&b.id)));
    rows
}

/// #EXP-2658: whether [`ci_needs_you`] reads `pr`'s runs (an open or draft
/// PR outside the merge queue; whose it is, it checks itself).
pub fn ci_needs_you_reads_pr(state: &str, merge_state: Option<&str>) -> bool {
    matches!(state, "open" | "draft") && !matches!(merge_state, Some("queued" | "testing"))
}

/// #EXP-2658: the runs [`ci_needs_you`] reads: the newest run per pipeline
/// of each pull request it reads ([`ci_needs_you_reads_pr`]), and the
/// newest release run per repository and pipeline. The Needs you rows (and
/// [`ci_badge`]) of `input` cut to these runs, their jobs and the jobs its
/// merge queue events name are those of `input`.
pub fn ci_needs_you_runs(input: &CiPageInput) -> HashSet<&str> {
    let prs: HashSet<&str> =
        input.pull_requests.iter().filter(|pr| ci_needs_you_reads_pr(&pr.state, pr.merge_state.as_deref())).map(|pr| pr.id.as_str()).collect();
    let (mut per_pr, mut per_repo): (HashSet<(&str, &str)>, HashSet<(&str, &str)>) = Default::default();
    let mut ids = HashSet::new();
    for run in newest_first(&input.runs) {
        let newest = match run.pull_request_id.as_deref() {
            Some(pr) if prs.contains(pr) => per_pr.insert((pr, run.name.as_str())),
            _ => ci_run_kind(run, &input.repos) == CiRunKind::Release && per_repo.insert((run.repository_id.as_str(), run.name.as_str())),
        };
        if newest {
            ids.insert(run.id.as_str());
        }
    }
    ids
}

/// `ciBadge` (nav-badges.json destination `ci`, #EXP-2247): the Needs you
/// rows, `attention`; none = no badge (live runs never badge).
pub fn ci_badge(input: &CiPageInput) -> CountBadgeValue {
    CountBadgeValue { count: ci_needs_you(input).len(), tone: CountBadgeTone::Attention }
}

/// One Running now row: a live merge queue run, or a live run of any other kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiLiveRow {
    /// `train.<id>` | `run.<id>`.
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub phone_subtitle: String,
    pub glyph: &'static str,
    pub tone: &'static str,
    /// Wide trailing: the ETA, else the elapsed time (a train), the
    /// duration, else copy.waitingForRunner (a run).
    pub meta: String,
    /// 0–99 against the typical run (a train with history), else None.
    pub progress: Option<i64>,
    /// The run a press opens; None = nothing to open yet.
    pub run_id: Option<String>,
}

/// RUNNING NOW (`ciRunningNow`, ci-page.json `runningCases`): the live merge
/// queue runs (per repository by name, oldest first), then the running and
/// queued runs that are not the queue's, newest first. `repository_id`
/// limits both.
pub fn ci_running_now(input: &CiPageInput, repository_id: Option<&str>) -> Vec<CiLiveRow> {
    let mut rows = Vec::new();
    for repo in ci_queue(input) {
        if repository_id.is_some_and(|id| id != repo.repository_id) {
            continue;
        }
        let name = repo.title.rsplit('/').next().unwrap_or(&repo.title).to_string();
        for now in repo.testing {
            let entry = &CI_PAGE["statusTones"][now.status];
            let (glyph, tone) = (entry["glyph"].as_str().unwrap_or_default(), entry["tone"].as_str().unwrap_or_default());
            let meta = now.eta.clone().unwrap_or_else(|| now.elapsed.clone());
            rows.push(CiLiveRow {
                id: format!("train.{}", now.train_id),
                title: now.title,
                subtitle: [name.as_str(), copy("kindWords.train"), now.subtitle.as_str()].join(" · "),
                phone_subtitle: [name.as_str(), meta.as_str()].join(" · "),
                glyph,
                tone,
                meta,
                progress: now.progress,
                run_id: now.run_id,
            });
        }
    }
    let live = CiRunFilter { status: CiFilter::Running, repository_id: repository_id.map(str::to_string), source: None };
    for row in ci_run_list(input, &live, Some(&[CiRunKind::PullRequest, CiRunKind::Release, CiRunKind::Branch])) {
        rows.push(CiLiveRow {
            id: format!("run.{}", row.id),
            meta: row.duration.clone().unwrap_or_else(|| copy("waitingForRunner").to_string()),
            title: row.title,
            subtitle: row.subtitle,
            phone_subtitle: row.phone_subtitle,
            glyph: row.glyph,
            tone: row.tone,
            progress: None,
            run_id: Some(row.id),
        });
    }
    rows
}

// ── #EXP-2214 MERGE QUEUE TAB ────────────────────────────────────────────

const LIVE_TRAIN: [&str; 4] = ["dispatching", "composing", "testing", "green"];

fn live_train(train: &CiPageTrain) -> bool {
    LIVE_TRAIN.contains(&train.state.as_str()) && train.finished_at.is_none()
}

/// One PR of a run testing now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiQueueMember {
    pub pull_request_id: String,
    pub identifier: String,
    pub title: String,
    pub author: Option<CiPageUser>,
}

/// The run testing now (one Card).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiQueueNow {
    pub train_id: String,
    pub title: String,
    pub subtitle: String,
    pub members: Vec<CiQueueMember>,
    pub status: &'static str,
    /// The run Open run opens; None before one exists.
    pub run_id: Option<String>,
    pub elapsed: String,
    pub eta: Option<String>,
    pub progress: Option<i64>,
}

/// One row of Up next, Not ready yet, Sent back or Landed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiQueueRow {
    pub id: String,
    pub pull_request_id: String,
    pub identifier: String,
    pub title: String,
    /// #EXP-2247: `#n · what` (the wait of a Not ready yet row; no pills).
    pub subtitle: String,
    pub glyph: &'static str,
    pub tone: &'static str,
    /// History rows: when it happened (drawn relative).
    pub at: Option<String>,
    /// `open-log` | `resume` | None.
    pub action: Option<&'static str>,
    pub run_id: Option<String>,
    pub job_id: Option<String>,
    pub url: Option<String>,
    /// Up next: the ⋯ menu (Merge now, Hold).
    pub menu: bool,
}

impl CiQueueRow {
    fn of(id: &str, pr: &CiPagePr) -> Self {
        CiQueueRow {
            id: id.to_string(),
            pull_request_id: pr.id.clone(),
            identifier: format!("#{}", pr.number),
            title: pr.title.clone(),
            subtitle: format!("#{}", pr.number),
            glyph: "ci-queued",
            tone: "neutral",
            at: None,
            action: None,
            run_id: None,
            job_id: None,
            url: None,
            menu: false,
        }
    }
}

/// One repository's merge queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiQueueRepo {
    pub repository_id: String,
    pub title: String,
    /// #EXP-2247 (the stat tiles are gone): `into main · 2 landed today ·
    /// typical run 7m 0s` (the last two only when there are any).
    pub caption: String,
    /// Phones: `main · 2 landed today`.
    pub phone_caption: String,
    /// The PRs testing + up next (the tab's count).
    pub in_queue: usize,
    /// Nothing testing, up next, not ready or sent back: folded into Quiet.
    pub quiet: bool,
    /// `copy.queue.quiet` (+ ` · {n} landed today`).
    pub quiet_caption: String,
    pub testing: Vec<CiQueueNow>,
    pub up_next: Vec<CiQueueRow>,
    pub waiting: Vec<CiQueueRow>,
    pub sent_back: Vec<CiQueueRow>,
    pub landed: Vec<CiQueueRow>,
}

/// The finished green merge queue runs of a repository: per train, the span
/// of its CI runs, newest first, at most `limits.etaSamples * 2`.
fn train_durations(input: &CiPageInput, repository_id: &str) -> Vec<i64> {
    let mut order: Vec<&str> = Vec::new();
    let mut by_train: HashMap<&str, Vec<&CiPageRun>> = HashMap::new();
    for run in &input.runs {
        let Some(train) = run.merge_train_id.as_deref().filter(|_| run.repository_id == repository_id) else { continue };
        if !by_train.contains_key(train) {
            order.push(train);
        }
        by_train.entry(train).or_default().push(run);
    }
    let mut spans: Vec<(i64, i64)> = Vec::new();
    let jobs = JobIndex::new(&input.jobs);
    for train in order {
        let runs = &by_train[train];
        if !runs.iter().all(|run| jobs.status(run) == CiRunStatus::Passed) {
            continue;
        }
        let starts: Option<Vec<i64>> = runs.iter().map(|run| ms_of(run.started_at.as_deref())).collect();
        let ends: Option<Vec<i64>> = runs.iter().map(|run| ms_of(run.completed_at.as_deref())).collect();
        let (Some(starts), Some(ends)) = (starts, ends) else { continue };
        let start = starts.into_iter().min().unwrap_or(0);
        let end = ends.into_iter().max().unwrap_or(0);
        spans.push((end, end - start));
    }
    spans.sort_by(|a, b| b.0.cmp(&a.0));
    spans.into_iter().take((limit("etaSamples") * 2).max(0) as usize).map(|(_, ms)| ms).collect()
}

/// `ciTypicalTrainMs`: the median of the repository's finished green merge
/// queue runs, None with fewer than `limits.etaSamples`.
pub fn ci_typical_train_ms(input: &CiPageInput, repository_id: &str) -> Option<i64> {
    let mut spans = train_durations(input, repository_id);
    spans.sort();
    if (spans.len() as i64) < limit("etaSamples") || spans.is_empty() {
        return None;
    }
    let mid = spans.len() / 2;
    Some(if spans.len() % 2 == 1 { spans[mid] } else { ((spans[mid - 1] + spans[mid]) as f64 / 2.0).round() as i64 })
}

/// `ciTrainEta`'s result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiTrainEta {
    pub eta: String,
    pub progress: i64,
}

/// `ciTrainEta` (ci-page.json `etaCases`): what is left of a run going
/// `elapsed_ms` against the typical run.
pub fn ci_train_eta(typical_ms: Option<i64>, elapsed_ms: i64) -> Option<CiTrainEta> {
    let typical = typical_ms.filter(|ms| *ms > 0)?;
    let left = typical - elapsed_ms;
    let eta = if left > 60_000 {
        copy("queue.left").replace("{n}", &((left as f64 / 60_000.0).ceil() as i64).to_string())
    } else {
        copy("queue.almostDone").to_string()
    };
    let progress = ((elapsed_ms as f64 / typical as f64) * 100.0).floor().clamp(0.0, 99.0) as i64;
    Some(CiTrainEta { eta, progress })
}

fn author_of(pr: &CiPagePr, input: &CiPageInput) -> Option<CiPageUser> {
    let starter = pr.root_session_id.as_deref().and_then(|id| input.sessions.iter().find(|s| s.id == id)).map(|s| s.user_id.as_str())?;
    input.users.iter().find(|user| user.id == starter).cloned()
}

fn list_of(items: &[String], max: usize) -> String {
    if items.len() <= max {
        items.join(", ")
    } else {
        format!("{} +{}", items[..max].join(", "), items.len() - max)
    }
}

fn file_names(files: &[String]) -> Vec<String> {
    files.iter().map(|file| file.rsplit('/').next().unwrap_or(file).to_string()).collect()
}

fn tries(n: i64) -> String {
    copy("queue.tries").replace("{n}", &n.to_string()).replace("{max}", &MERGE_TRAIN.limits.bounces.to_string())
}

fn base_caption(train: &CiPageTrain) -> String {
    match train.base_sha.as_deref() {
        Some(sha) => copy("queue.base").replace("{base}", &train.base).replace("{sha}", &sha.chars().take(7).collect::<String>()),
        None => train.base.clone(),
    }
}

fn sha7(sha: &str) -> String {
    sha.chars().take(7).collect()
}

/// THE MERGE QUEUE TAB (`ciQueue`, ci-page.json `queueCases`; the TS doc
/// comment is the rule), per repository by name.
pub fn ci_queue<'a>(input: &'a CiPageInput) -> Vec<CiQueueRepo> {
    let jobs = JobIndex::new(&input.jobs);
    let now = ms_of(Some(&input.now)).unwrap_or(0);
    let since = now - limit("historyHours") * 3_600_000;
    let today = local_day(now, input.utc_offset_minutes);
    let pr_of = |id: &str| input.pull_requests.iter().find(|pr| pr.id == id);
    let event_at = |e: &CiPageTrainEvent| ms_of(Some(&e.created_at)).unwrap_or(0);
    // A JS Set: first appearance; the result is sorted by name below.
    let mut ids: Vec<&str> = Vec::new();
    let mut add = |id: &'a str| {
        if !ids.contains(&id) {
            ids.push(id);
        }
    };
    for train in input.trains.iter().filter(|t| live_train(t)) {
        add(&train.repository_id);
    }
    for pr in &input.pull_requests {
        if pr.state == "open" && pr.merge_state.as_deref().is_some_and(|s| ["queued", "testing", "held", "conflict", "failing"].contains(&s)) {
            add(&pr.repository_id);
        }
    }
    for event in &input.train_events {
        if event_at(event) >= since {
            add(&event.repository_id);
        }
    }
    let history = limit("history").max(0) as usize;
    let mut out = Vec::new();
    for repository_id in ids {
        let typical = ci_typical_train_ms(input, repository_id);
        let mut live: Vec<&CiPageTrain> = input.trains.iter().filter(|t| t.repository_id == repository_id && live_train(t)).collect();
        live.sort_by(|a, b| ms_of(Some(&a.created_at)).unwrap_or(0).cmp(&ms_of(Some(&b.created_at)).unwrap_or(0)).then_with(|| a.id.cmp(&b.id)));
        let testing: Vec<CiQueueNow> = live
            .iter()
            .map(|train| {
                let members: Vec<CiQueueMember> = train
                    .units
                    .iter()
                    .flatten()
                    .filter_map(|id| pr_of(id))
                    .map(|pr| CiQueueMember {
                        pull_request_id: pr.id.clone(),
                        identifier: format!("#{}", pr.number),
                        title: pr.title.clone(),
                        author: author_of(pr, input),
                    })
                    .collect();
                let own: Vec<CiPageRun> = input.runs.iter().filter(|run| run.merge_train_id.as_deref() == Some(train.id.as_str())).cloned().collect();
                let runs = newest_first(&own);
                let statuses: Vec<(&CiPageRun, CiRunStatus)> = runs.iter().map(|run| (*run, jobs.status(run))).collect();
                let status = rolled_up(&statuses.iter().map(|(_, s)| *s).collect::<Vec<_>>());
                let deciding = statuses.iter().find(|(_, s)| *s == status).map(|(run, _)| run.id.clone());
                let started = runs.iter().filter_map(|run| ms_of(run.started_at.as_deref())).min();
                let eta = started.and_then(|started| ci_train_eta(typical, now - started));
                let mut parts = vec![base_caption(train)];
                if train.attempt > 0 {
                    parts.push(copy("queue.rerun").to_string());
                }
                if train.bisect_of.is_some() && !train.pending.is_empty() {
                    parts.push(copy("queue.split").replace("{count}", &train.pending.len().to_string()));
                }
                if train.untested {
                    parts.push(copy("queue.untested").to_string());
                }
                CiQueueNow {
                    train_id: train.id.clone(),
                    title: if members.len() == 1 {
                        members[0].title.clone()
                    } else {
                        copy("batchTitle").replace("{numbers}", &members.iter().map(|m| m.identifier.clone()).collect::<Vec<_>>().join(", "))
                    },
                    subtitle: parts.join(" · "),
                    members,
                    status: status.id(),
                    run_id: deciding,
                    elapsed: match started {
                        None => copy("waitingForRunner").to_string(),
                        Some(started) => copy("queue.runningFor").replace("{duration}", &format_check_duration(now - started)),
                    },
                    eta: eta.as_ref().map(|e| e.eta.clone()),
                    progress: eta.map(|e| e.progress),
                }
            })
            .collect();
        let open: Vec<&CiPagePr> = input.pull_requests.iter().filter(|pr| pr.repository_id == repository_id && pr.state == "open").collect();
        let mut queued: Vec<&CiPagePr> = open.iter().copied().filter(|pr| pr.merge_state.as_deref() == Some("queued")).collect();
        queued.sort_by(|a, b| a.merge_position.unwrap_or(i64::MAX).cmp(&b.merge_position.unwrap_or(i64::MAX)).then(a.number.cmp(&b.number)));
        let up_next: Vec<CiQueueRow> = queued
            .iter()
            .map(|pr| CiQueueRow {
                subtitle: std::iter::once(format!("#{}", pr.number))
                    .chain(if pr.merge_now {
                        Some(copy("queue.mergeNow").to_string())
                    } else {
                        pr.merge_position.filter(|p| *p != 0).map(|p| copy("queue.position").replace("{ordinal}", &ordinal(p)))
                    })
                    .collect::<Vec<_>>()
                    .join(" · "),
                glyph: if pr.merge_now { "zap" } else { "ci-queued" },
                tone: if pr.merge_now { "warning" } else { "neutral" },
                menu: true,
                ..CiQueueRow::of(&pr.id, pr)
            })
            .collect();
        let mut waiting_prs: Vec<&CiPagePr> = open
            .iter()
            .copied()
            .filter(|pr| matches!(pr.merge_state.as_deref(), Some("checks" | "held" | "conflict" | "failing")))
            .collect();
        waiting_prs.sort_by_key(|pr| pr.number);
        let waiting: Vec<CiQueueRow> = waiting_prs
            .iter()
            .map(|pr| {
                let state = pr.merge_state.as_deref().unwrap_or_default();
                let held = state == "held";
                let text = if held {
                    copy_opt(&format!("queue.holds.{}", pr.merge_hold.as_deref().unwrap_or("person"))).unwrap_or(copy("queue.holds.person"))
                } else if state == "checks" {
                    copy_opt(&format!("queue.waits.{}", pr.merge_wait.as_deref().unwrap_or("checks"))).unwrap_or(copy("queue.waits.checks"))
                } else {
                    copy(&format!("queue.waits.{state}"))
                };
                let tone = if state == "conflict" || state == "failing" || (state == "checks" && pr.merge_wait.as_deref() == Some("failing")) {
                    "danger"
                } else if state == "checks" && pr.merge_wait.as_deref().unwrap_or("checks") == "checks" {
                    "info"
                } else {
                    "neutral"
                };
                CiQueueRow {
                    subtitle: format!("#{} · {text}", pr.number),
                    glyph: if held {
                        "pr-hold"
                    } else if tone == "danger" {
                        "ci-failed"
                    } else if tone == "info" {
                        "ci-running"
                    } else {
                        "ci-queued"
                    },
                    tone: if held { "warning" } else { tone },
                    action: (held && pr.merge_hold.as_deref().is_some_and(|hold| hold != "person")).then_some("resume"),
                    ..CiQueueRow::of(&pr.id, pr)
                }
            })
            .collect();
        let mut events: Vec<&CiPageTrainEvent> =
            input.train_events.iter().filter(|e| e.repository_id == repository_id && event_at(e) >= since).collect();
        events.sort_by(|a, b| event_at(b).cmp(&event_at(a)).then_with(|| a.id.cmp(&b.id)));
        let sent_back: Vec<CiQueueRow> = events
            .iter()
            .filter(|e| e.kind == "failing" || e.kind == "conflict")
            .take(history)
            .filter_map(|e| {
                let pr = pr_of(&e.pull_request_id)?;
                let job = e.ci_job_id.as_deref().and_then(|id| input.jobs.iter().find(|job| job.id == id));
                let failing = e.kind == "failing";
                let subtitle = if failing {
                    format!("#{} · {} · {}", pr.number, copy("queue.failedIn").replace("{checks}", &list_of(&e.checks, 2)), tries(e.attempt))
                } else {
                    format!("#{} · {} · {}", pr.number, copy("queue.conflictIn").replace("{files}", &list_of(&file_names(&e.files), 2)), tries(e.attempt))
                };
                let open_log = failing && (job.is_some() || e.job_url.is_some());
                Some(CiQueueRow {
                    subtitle,
                    glyph: if failing { "ci-failed" } else { "pr-conflict" },
                    tone: "danger",
                    at: Some(e.created_at.clone()),
                    action: open_log.then_some("open-log"),
                    run_id: job.filter(|_| open_log).map(|job| job.run_id.clone()),
                    job_id: job.filter(|_| open_log).map(|job| job.id.clone()),
                    url: if open_log && job.is_none() { e.job_url.clone() } else { None },
                    ..CiQueueRow::of(&e.id, pr)
                })
            })
            .collect();
        // A PR sent back in the window is listed there, not again here.
        let sent_back_prs: HashSet<&str> = sent_back.iter().map(|row| row.pull_request_id.as_str()).collect();
        let not_ready: Vec<CiQueueRow> = waiting
            .into_iter()
            .filter(|row| {
                let state = pr_of(&row.pull_request_id).and_then(|pr| pr.merge_state.as_deref());
                !(matches!(state, Some("conflict" | "failing")) && sent_back_prs.contains(row.pull_request_id.as_str()))
            })
            .collect();
        let landed_events: Vec<&CiPageTrainEvent> = events.iter().copied().filter(|e| e.kind == "landed").collect();
        let landed: Vec<CiQueueRow> = landed_events
            .iter()
            .take(history)
            .filter_map(|e| {
                let pr = pr_of(&e.pull_request_id)?;
                let train = e.merge_train_id.as_deref().and_then(|id| input.trains.iter().find(|t| t.id == id));
                let untested = train.is_some_and(|t| t.untested);
                let mut others: Vec<i64> = landed_events
                    .iter()
                    .filter(|o| o.merge_train_id.is_some() && o.merge_train_id == e.merge_train_id && o.pull_request_id != e.pull_request_id)
                    .filter_map(|o| pr_of(&o.pull_request_id).map(|p| p.number))
                    .collect();
                others.sort();
                let mut parts: Vec<String> = vec![format!("#{}", pr.number)];
                if untested {
                    parts.push(copy("queue.mergedNow").to_string());
                } else if !others.is_empty() {
                    parts.push(copy("queue.landedWith").replace("{numbers}", &numbers_text(&others)));
                }
                if let Some(sha) = e.sha.as_deref() {
                    parts.push(sha7(sha));
                }
                Some(CiQueueRow {
                    subtitle: parts.join(" · "),
                    glyph: if untested { "zap" } else { "ci-passed" },
                    tone: if untested { "warning" } else { "success" },
                    at: Some(e.created_at.clone()),
                    ..CiQueueRow::of(&e.id, pr)
                })
            })
            .collect();
        let is_today = |e: &CiPageTrainEvent| local_day(event_at(e), input.utc_offset_minutes) == today;
        let base = match testing.first() {
            Some(now) => input.trains.iter().find(|t| t.id == now.train_id).map(|t| t.base.clone()).unwrap_or_default(),
            None => open
                .iter()
                .find(|pr| pr.merge_state.as_deref() == Some("queued"))
                .map(|pr| pr.base.clone())
                .or_else(|| events.first().map(|e| e.base.clone()))
                .or_else(|| open.first().map(|pr| pr.base.clone()))
                .unwrap_or_else(|| "main".to_string()),
        };
        let landed_today = landed_events.iter().filter(|e| is_today(e)).count();
        let today_text = (landed_today > 0).then(|| copy("queue.landedToday").replace("{n}", &landed_today.to_string()));
        let typical_run = typical.map(|ms| copy("queue.typicalRun").replace("{duration}", &format_check_duration(ms)));
        let join = |parts: Vec<Option<String>>| parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        out.push(CiQueueRepo {
            repository_id: repository_id.to_string(),
            title: repo_name(&input.repos, repository_id),
            caption: join(vec![Some(copy("queue.into").replace("{base}", &base)), today_text.clone(), typical_run]),
            phone_caption: join(vec![Some(base.clone()), today_text.clone()]),
            in_queue: testing.iter().map(|t| t.members.len()).sum::<usize>() + up_next.len(),
            quiet: testing.is_empty() && up_next.is_empty() && not_ready.is_empty() && sent_back.is_empty(),
            quiet_caption: join(vec![Some(copy("queue.quiet").to_string()), today_text]),
            testing,
            up_next,
            waiting: not_ready,
            sent_back,
            landed,
        });
    }
    out.sort_by(|a, b| a.title.cmp(&b.title).then_with(|| a.repository_id.cmp(&b.repository_id)));
    out
}

/// One runner row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiRunnerRow {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub online: bool,
    pub busy: Option<String>,
    pub queue: Option<String>,
    pub offline_since: Option<String>,
}

/// A runner's labels: its OS, then its own lower-cased.
pub fn ci_runner_labels(runner: &CiPageRunner) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for label in runner_os_label(runner.platform.as_deref()).map(str::to_string).into_iter().chain(runner.labels.iter().map(|l| l.to_lowercase())) {
        if !out.contains(&label) {
            out.push(label);
        }
    }
    out
}

/// `ciRunnerRows`: online first, then by name.
pub fn ci_runner_rows(input: &CiPageInput) -> Vec<CiRunnerRow> {
    let at = ms_of(Some(&input.now)).unwrap_or(0);
    let mut rows: Vec<CiRunnerRow> = input
        .runners
        .iter()
        .map(|runner| {
            let labels = ci_runner_labels(runner);
            let is_online = online(runner, at);
            let busy = input.jobs.iter().filter(|job| job.status == "in_progress" && job.runner_device_id.as_deref() == Some(runner.id.as_str())).count();
            let queued = input
                .jobs
                .iter()
                .filter(|job| {
                    ci_source(&job.provider) == CiSource::Exponential
                        && job.status == "queued"
                        && job.runner_device_id.is_none()
                        && job.runs_on.iter().all(|label| labels.contains(&label.to_lowercase()))
                })
                .count();
            CiRunnerRow {
                id: runner.id.clone(),
                title: runner.label.clone(),
                subtitle: if labels.is_empty() { copy("runners.noLabels").to_string() } else { labels.join(", ") },
                online: is_online,
                busy: is_online.then(|| copy("runners.busy").replace("{busy}", &busy.to_string()).replace("{slots}", &runner.slots.to_string())),
                queue: (queued > 0).then(|| copy("runners.queue").replace("{count}", &queued.to_string())),
                offline_since: if is_online { None } else { runner.last_seen_at.clone() },
            }
        })
        .collect();
    rows.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.title.cmp(&b.title)).then_with(|| a.id.cmp(&b.id)));
    rows
}

/// #EXP-2580 (ci-page.json FLAKY CHECKS): a registry row of the merge queue tab.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiFlakeRow {
    pub id: String,
    pub title: String,
    /// The repository's last segment; None on the repo page (one repository).
    pub repo: Option<String>,
    /// copy.flakes.one | copy.flakes.other with {count}.
    pub badge: String,
    pub last_seen_at: String,
}

/// `ciFlakeRows`: the flaky checks, most flakes first (then the newest, then
/// by name), at most `limits.flakes`; one repository's on the repo page.
pub fn ci_flake_rows(input: &CiPageInput, repository_id: Option<&str>) -> Vec<CiFlakeRow> {
    let mut flakes: Vec<&CiPageFlake> = input.flakes.iter().filter(|flake| repository_id.is_none_or(|id| flake.repository_id == id)).collect();
    flakes.sort_by(|a, b| b.flakes.cmp(&a.flakes).then_with(|| b.last_seen_at.cmp(&a.last_seen_at)).then_with(|| a.name.cmp(&b.name)));
    flakes
        .into_iter()
        .take(limit("flakes").max(0) as usize)
        .map(|flake| {
            let full = repo_name(&input.repos, &flake.repository_id);
            CiFlakeRow {
                id: format!("{}:{}", flake.repository_id, flake.name),
                title: flake.name.clone(),
                repo: repository_id.is_none().then(|| full.rsplit('/').next().unwrap_or(&full).to_string()),
                badge: if flake.flakes == 1 { copy("flakes.one").to_string() } else { copy("flakes.other").replace("{count}", &flake.flakes.to_string()) },
                last_seen_at: flake.last_seen_at.clone(),
            }
        })
        .collect()
}

/// `ciTabCounts` (#EXP-2247; after each label, muted; 0 = none): the Needs
/// you rows, the merge queue's PRs (testing + up next), the runners.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CiTabCounts {
    pub overview: usize,
    pub train: usize,
    pub runners: usize,
}

impl CiTabCounts {
    pub fn of(self, tab: CiTab) -> usize {
        match tab {
            CiTab::Overview => self.overview,
            CiTab::Train => self.train,
            CiTab::Runners => self.runners,
        }
    }
}

pub fn ci_tab_counts(input: &CiPageInput) -> CiTabCounts {
    CiTabCounts {
        overview: ci_needs_you(input).len(),
        train: ci_queue(input).iter().map(|repo| repo.in_queue).sum(),
        runners: input.runners.len(),
    }
}

// ── #EXP-2214 THE RUN PAGE'S CONTEXT ─────────────────────────────────────

/// What happened to one PR of a merge queue run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiRunOutcome {
    pub pull_request_id: String,
    pub identifier: String,
    pub title: String,
    pub text: String,
    pub glyph: String,
    pub tone: String,
    /// A failing PR's red job IN THIS RUN (Open log selects it).
    pub job_id: Option<String>,
}

/// `ciRunContext`: why the run exists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiRunContext {
    pub kind: CiRunKind,
    /// copy.kinds[kind]; a pull request run `Pull request #n`.
    pub badge: String,
    /// A merge queue run's batch title, else None.
    pub title: Option<String>,
    /// A merge queue run: `main @ 3db841e`.
    pub caption: Option<String>,
    pub outcome: Vec<CiRunOutcome>,
}

/// `ciRunContext` (ci-page.json `runContextCases`; the TS doc comment is the
/// rule). Reads `repos`, `pull_requests`, `trains`, `train_events`, `jobs`.
pub fn ci_run_context(run: &CiPageRun, input: &CiPageInput) -> CiRunContext {
    let kind = ci_run_kind(run, &input.repos);
    let pr = run.pull_request_id.as_deref().and_then(|id| input.pull_requests.iter().find(|pr| pr.id == id));
    let badge = match pr {
        Some(pr) if kind == CiRunKind::PullRequest => copy("pullRequest").replace("{number}", &pr.number.to_string()),
        _ => copy(&format!("kinds.{}", kind.id())).to_string(),
    };
    let train = run.merge_train_id.as_deref().and_then(|id| input.trains.iter().find(|t| t.id == id));
    let Some(train) = train.filter(|_| kind == CiRunKind::Train) else {
        let title = if kind == CiRunKind::Train { batch_title(run, input) } else { None };
        return CiRunContext { kind, badge, title, caption: None, outcome: Vec::new() };
    };
    let outcome = train
        .units
        .iter()
        .flatten()
        .filter_map(|id| {
            let member = input.pull_requests.iter().find(|p| &p.id == id)?;
            let mut events: Vec<&CiPageTrainEvent> = input
                .train_events
                .iter()
                .filter(|e| &e.pull_request_id == id && e.merge_train_id.as_deref() == Some(train.id.as_str()) && matches!(e.kind.as_str(), "landed" | "failing" | "conflict"))
                .collect();
            events.sort_by(|a, b| ms_of(Some(&b.created_at)).unwrap_or(0).cmp(&ms_of(Some(&a.created_at)).unwrap_or(0)));
            let event = events.first();
            let row = |text: String, glyph: &'static str, tone: &'static str, job_id: Option<String>| CiRunOutcome {
                pull_request_id: id.clone(),
                identifier: format!("#{}", member.number),
                title: member.title.clone(),
                text,
                glyph: glyph.to_string(),
                tone: tone.to_string(),
                job_id,
            };
            Some(match event.map(|e| e.kind.as_str()) {
                Some("landed") => {
                    let event = event.unwrap();
                    if train.untested {
                        row(copy("queue.outcome.untested").to_string(), "zap", "warning", None)
                    } else {
                        row(copy("queue.outcome.landed").replace("{sha}", &sha7(event.sha.as_deref().unwrap_or_default())), "ci-passed", "success", None)
                    }
                }
                Some("failing") => {
                    let event = event.unwrap();
                    let job = event.ci_job_id.as_deref().and_then(|jid| input.jobs.iter().find(|j| j.id == jid && j.run_id == run.id));
                    let text = copy("queue.outcome.failing").replace("{checks}", &list_of(&event.checks, 2)).replace("{tries}", &tries(event.attempt));
                    row(text, "ci-failed", "danger", job.map(|j| j.id.clone()))
                }
                Some(_) => {
                    let event = event.unwrap();
                    let text =
                        copy("queue.outcome.conflict").replace("{files}", &list_of(&file_names(&event.files), 2)).replace("{tries}", &tries(event.attempt));
                    row(text, "pr-conflict", "danger", None)
                }
                None if member.merge_state.as_deref() == Some("testing") && member.merge_train_id.as_deref() == Some(train.id.as_str()) => {
                    row(copy("queue.outcome.testing").to_string(), "ci-running", "info", None)
                }
                None => row(copy("queue.outcome.requeued").to_string(), "ci-queued", "neutral", None),
            })
        })
        .collect();
    CiRunContext { kind, badge, title: batch_title(run, input), caption: Some(base_caption(train)), outcome }
}

// ── #EXP-2665 THE RUNS LIST (GitHub Actions style) ────────────────────────
// Danny 2026-12-09: "i just wanna see what runs currently is queded has run
// and detail view. just like in github". ONE list: running, then queued,
// then finished newest first; filters for status, repository, branch and
// event; nothing asks the viewer to act. The badge counts running jobs.

/// The runs list's Status picker (`CI_RUNS_STATUSES`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CiRunsStatus {
    #[default]
    All,
    Running,
    Queued,
    Passed,
    Failed,
    Cancelled,
}

/// `CI_RUNS_STATUSES`: the Status picker's order.
pub const CI_RUNS_STATUSES: [CiRunsStatus; 6] =
    [CiRunsStatus::All, CiRunsStatus::Running, CiRunsStatus::Queued, CiRunsStatus::Passed, CiRunsStatus::Failed, CiRunsStatus::Cancelled];

impl CiRunsStatus {
    pub fn id(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Running => "running",
            Self::Queued => "queued",
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(value: &str) -> Self {
        CI_RUNS_STATUSES.into_iter().find(|status| status.id() == value).unwrap_or_default()
    }

    /// copy.runs.statuses[id].
    pub fn label(self) -> &'static str {
        copy(&format!("runs.statuses.{}", self.id()))
    }

    fn admits(self, status: CiRunStatus) -> bool {
        self == Self::All || self.id() == status.id()
    }
}

fn kind_filter_de<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<CiRunKind>, D::Error> {
    let value: Option<String> = Option::deserialize(deserializer)?;
    Ok(value.as_deref().and_then(CiRunKind::parse))
}

fn kind_filter_ser<S: serde::Serializer>(kind: &Option<CiRunKind>, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(kind_filter_id(*kind))
}

/// `CiRunsFilter` (`CI_RUNS_ALL` = the default).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiRunsFilter {
    #[serde(default)]
    pub status: CiRunsStatus,
    #[serde(default)]
    pub repository_id: Option<String>,
    /// A run's ref.
    #[serde(default)]
    pub branch: Option<String>,
    /// `ciRunKind` (None = `all`; the old Merge queue tab is `train`).
    #[serde(default, deserialize_with = "kind_filter_de", serialize_with = "kind_filter_ser")]
    pub event: Option<CiRunKind>,
}

impl CiRunsFilter {
    /// Anything narrowed (the repository only when not `fixed`).
    pub fn narrowed(&self, fixed: bool) -> bool {
        self.status != CiRunsStatus::All || self.branch.is_some() || self.event.is_some() || (!fixed && self.repository_id.is_some())
    }
}

/// One row of THE runs list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiRunsRow {
    #[serde(flatten)]
    pub row: CiRunListRow,
    /// Wide subtitle: `repo · ref · trigger · workflow`.
    pub detail: String,
    /// Phones: `repo · ref` (the age follows, drawn relative).
    pub phone_detail: String,
    /// The duration, else copy.runs.queued.
    pub meta: String,
}

fn live_rank(status: CiRunStatus) -> u8 {
    match status {
        CiRunStatus::Running => 0,
        CiRunStatus::Queued => 1,
        _ => 2,
    }
}

/// The runs of the window (live always; finished within `recentDays`), each
/// with its status from ONE jobs-by-run index, in list order: running,
/// queued, then finished, newest first within each, ties by id.
fn runs_in_window(input: &CiPageInput) -> Vec<(&CiPageRun, CiRunStatus)> {
    let now = ms_of(Some(&input.now)).unwrap_or(0);
    let since = now - limit("recentDays") * 86_400_000;
    let jobs = JobIndex::new(&input.jobs);
    let mut out: Vec<(&CiPageRun, CiRunStatus, i64)> = Vec::new();
    for run in &input.runs {
        let status = jobs.status(run);
        let at = run_at(run);
        if live_rank(status) == 2 && at < since {
            continue;
        }
        out.push((run, status, at));
    }
    out.sort_by(|a, b| live_rank(a.1).cmp(&live_rank(b.1)).then_with(|| b.2.cmp(&a.2)).then_with(|| a.0.id.cmp(&b.0.id)));
    out.into_iter().map(|(run, status, _)| (run, status)).collect()
}

/// `ciRuns`: THE runs list (ci-page.json `runsCases`), at most
/// `limits.runsList`.
pub fn ci_runs(input: &CiPageInput, filter: &CiRunsFilter) -> Vec<CiRunsRow> {
    let max = limit("runsList").max(0) as usize;
    let mut rows = Vec::new();
    for (run, status) in runs_in_window(input) {
        if !filter.status.admits(status) {
            continue;
        }
        if filter.repository_id.as_deref().is_some_and(|id| id != run.repository_id) {
            continue;
        }
        if filter.branch.as_deref().is_some_and(|branch| run.r#ref.as_deref() != Some(branch)) {
            continue;
        }
        if filter.event.is_some_and(|event| event != ci_run_kind(run, &input.repos)) {
            continue;
        }
        let row = run_row_of(run, input, status);
        let detail = [row.repo.as_str(), row.r#ref.as_str(), row.trigger.as_str(), row.workflow.as_str()].join(" · ");
        let phone_detail = [row.repo.as_str(), row.r#ref.as_str()].join(" · ");
        let meta = row.duration.clone().unwrap_or_else(|| copy("runs.queued").to_string());
        rows.push(CiRunsRow { row, detail, phone_detail, meta });
        if rows.len() >= max {
            break;
        }
    }
    rows
}

/// `ciRunsRepoOptions`: All repositories, then every repository with a run
/// in the window, by name.
pub fn ci_runs_repo_options(input: &CiPageInput) -> Vec<CiOption> {
    let mut ids: Vec<&str> = Vec::new();
    let mut seen = HashSet::new();
    for (run, _) in runs_in_window(input) {
        if seen.insert(run.repository_id.as_str()) {
            ids.push(&run.repository_id);
        }
    }
    let mut named: Vec<CiOption> = ids.into_iter().map(|id| CiOption { label: repo_name(&input.repos, id), value: id.to_string() }).collect();
    named.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.value.cmp(&b.value)));
    let mut out = vec![CiOption { label: copy("runs.repositories.all").to_string(), value: "all".into() }];
    out.extend(named);
    out
}

/// `ciRunsBranchOptions` (ci-page.json `branchCases`): All branches, then
/// the distinct refs of the window's runs (of `repository_id` when given) by
/// their newest run; merge queue refs and tag runs left out.
pub fn ci_runs_branch_options(input: &CiPageInput, repository_id: Option<&str>) -> Vec<CiOption> {
    let mut newest: HashMap<&str, i64> = HashMap::new();
    for run in &input.runs {
        if repository_id.is_some_and(|id| id != run.repository_id) {
            continue;
        }
        let Some(r#ref) = run.r#ref.as_deref().filter(|r| !r.is_empty()) else { continue };
        if run.trigger == "tag" || r#ref.starts_with("exp-train/") {
            continue;
        }
        let at = run_at(run);
        let entry = newest.entry(r#ref).or_insert(i64::MIN);
        if at > *entry {
            *entry = at;
        }
    }
    let in_window: HashSet<&str> = runs_in_window(input).into_iter().filter_map(|(run, _)| run.r#ref.as_deref()).collect();
    let mut refs: Vec<(&str, i64)> = newest.into_iter().filter(|(r, _)| in_window.contains(r)).collect();
    refs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let mut out = vec![CiOption { label: copy("runs.branches.all").to_string(), value: "all".into() }];
    out.extend(refs.into_iter().take(limit("branchOptions").max(0) as usize).map(|(r, _)| CiOption { label: r.to_string(), value: r.to_string() }));
    out
}

/// `ciRunningJobs` (#EXP-2665, nav-badges.json destination `ci`,
/// `runningJobsCases`): the jobs in progress of the runs still pending,
/// `muted`; 0 = no badge. `pending_jobs` = each pending run's jobs' statuses
/// (a host with a jobs-by-run index reads only those).
pub fn ci_running_jobs_of<'a>(pending_jobs: impl IntoIterator<Item = &'a str>) -> CountBadgeValue {
    CountBadgeValue { count: pending_jobs.into_iter().filter(|status| *status == "in_progress").count(), tone: CountBadgeTone::Muted }
}

/// [`ci_running_jobs_of`] over a whole input.
pub fn ci_running_jobs(runs: &[CiPageRun], jobs: &[CiPageJob]) -> CountBadgeValue {
    let pending: HashSet<&str> = runs.iter().filter(|run| run.state == "pending").map(|run| run.id.as_str()).collect();
    ci_running_jobs_of(jobs.iter().filter(|job| pending.contains(job.run_id.as_str())).map(|job| job.status.as_str()))
}

/// ci-page.json `scenario` as the page's input (the specimen ×4).
pub fn scenario() -> CiPageInput {
    serde_json::from_value(CI_PAGE["scenario"].clone()).expect("the scenario hydrates")
}

/// #EXP-2580: ci-page.json `specimenFlakes`, the registry the CI specimen's
/// Merge queue draws over [`scenario`].
pub fn specimen_flakes() -> Vec<CiPageFlake> {
    serde_json::from_value(CI_PAGE["specimenFlakes"].clone()).expect("specimenFlakes hydrates")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The FULL file (its cases): `CI_PAGE` may be the slim copy (#EXP-2444).
    fn fixture() -> &'static Value {
        static FULL: LazyLock<Value> = LazyLock::new(|| {
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/ci-page.json")).expect("ci-page.json parses")
        });
        &FULL
    }

    fn filter_of(case: &Value) -> CiRunFilter {
        serde_json::from_value(case["filter"].clone()).unwrap()
    }

    #[test]
    fn run_groups_match_the_fixture() {
        let input = scenario();
        let cases = fixture()["runGroupsCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let kinds: Option<Vec<CiRunKind>> = serde_json::from_value(case["kinds"].clone()).unwrap();
            assert_eq!(json!(ci_run_groups(&input, &filter_of(case), kinds.as_deref())), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn flake_rows_match_the_fixture() {
        let cases = fixture()["flakeCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let mut input = scenario();
            input.flakes = serde_json::from_value(case["flakes"].clone()).unwrap();
            assert_eq!(json!(ci_flake_rows(&input, case["repositoryId"].as_str())), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn needs_you_matches_the_fixture() {
        let cases = fixture()["needsCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input: CiPageInput = serde_json::from_value(case["input"].clone()).unwrap();
            assert_eq!(json!(ci_needs_you(&input)), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn running_now_matches_the_fixture() {
        let input = scenario();
        let cases = fixture()["runningCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            assert_eq!(json!(ci_running_now(&input, case["repositoryId"].as_str())), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn kind_filters_match_the_copy() {
        let ids: Vec<&str> = CI_KIND_FILTERS.iter().map(|kind| kind_filter_id(*kind)).collect();
        assert_eq!(ids, ["all", "pull_request", "train", "release", "branch"]);
        for kind in CI_KIND_FILTERS {
            assert!(!kind_filter_label(kind).is_empty());
        }
    }

    #[test]
    fn queue_matches_the_fixture() {
        let cases = fixture()["queueCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            // The case's `input` overrides the scenario's keys.
            let mut world = fixture()["scenario"].clone();
            if let Some(over) = case["input"].as_object() {
                for (key, value) in over {
                    world[key] = value.clone();
                }
            }
            let input: CiPageInput = serde_json::from_value(world).unwrap();
            assert_eq!(json!(ci_queue(&input)), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn run_kinds_match_the_fixture() {
        let cases = fixture()["kindCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let mut run = json!({"id": "x", "repositoryId": "", "number": 0, "name": "", "state": ""});
            for (key, value) in case["run"].as_object().unwrap() {
                run[key] = value.clone();
            }
            let run: CiPageRun = serde_json::from_value(run).unwrap();
            let repos: Vec<CiPageRepo> = serde_json::from_value(case["repos"].clone()).unwrap();
            assert_eq!(json!(ci_run_kind(&run, &repos)), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn run_contexts_match_the_fixture() {
        let input = scenario();
        let cases = fixture()["runContextCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let run = input.runs.iter().find(|run| Some(run.id.as_str()) == case["run"].as_str()).unwrap();
            assert_eq!(json!(ci_run_context(run, &input)), case["expected"], "{}", case["run"]);
        }
    }

    #[test]
    fn typical_train_matches_the_fixture() {
        let input = scenario();
        let cases = fixture()["typicalTrainMs"].as_object().unwrap();
        assert!(!cases.is_empty());
        for (repo, ms) in cases {
            assert_eq!(json!(ci_typical_train_ms(&input, repo)), *ms, "{repo}");
        }
    }

    #[test]
    fn eta_matches_the_fixture() {
        let cases = fixture()["etaCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let got = ci_train_eta(case["typicalMs"].as_i64(), case["elapsedMs"].as_i64().unwrap());
            assert_eq!(json!(got), case["expected"], "{case}");
        }
    }

    #[test]
    fn day_titles_match_the_fixture() {
        for case in fixture()["dayTitleCases"].as_array().unwrap() {
            let got = ci_day_title(case["day"].as_str().unwrap(), case["now"].as_str().unwrap(), case["utcOffsetMinutes"].as_i64().unwrap());
            assert_eq!(got, case["expected"].as_str().unwrap(), "{}", case["day"]);
        }
    }

    #[test]
    fn runner_chip_matches_the_fixture() {
        let (label, online) = ci_runner_chip(&scenario()).unwrap();
        assert_eq!(json!({"label": label, "online": online}), fixture()["runnerChip"]);
    }

    #[test]
    fn repo_options_match_the_fixture() {
        assert_eq!(json!(ci_repo_options(&scenario())), fixture()["repoOptions"]);
    }

    #[test]
    fn tab_counts_match_the_fixture() {
        assert_eq!(json!(ci_tab_counts(&scenario())), fixture()["tabCounts"]);
    }

    #[test]
    fn runner_rows_match_the_fixture() {
        assert_eq!(json!(ci_runner_rows(&scenario())), fixture()["runners"]);
    }

    #[test]
    fn badges_match_the_fixture() {
        let cases = fixture()["badgeCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input: CiPageInput = serde_json::from_value(case["input"].clone()).unwrap();
            assert_eq!(json!(ci_badge(&input)), case["expected"], "{}", case["name"]);
        }
    }

    /// #EXP-2665: a case's `input` overrides the scenario's keys.
    fn case_input(case: &Value) -> CiPageInput {
        let mut world = fixture()["scenario"].clone();
        if let Some(over) = case["input"].as_object() {
            for (key, value) in over {
                world[key] = value.clone();
            }
        }
        serde_json::from_value(world).unwrap()
    }

    #[test]
    fn runs_match_the_fixture() {
        let cases = fixture()["runsCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let filter: CiRunsFilter = serde_json::from_value(case["filter"].clone()).unwrap();
            assert_eq!(json!(ci_runs(&case_input(case), &filter)), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn runs_filter_round_trips() {
        let filter = CiRunsFilter { status: CiRunsStatus::Failed, repository_id: None, branch: Some("main".into()), event: Some(CiRunKind::Train) };
        assert_eq!(json!(filter), json!({"status": "failed", "repositoryId": null, "branch": "main", "event": "train"}));
        assert_eq!(serde_json::from_value::<CiRunsFilter>(json!(filter)).unwrap(), filter);
    }

    #[test]
    fn branches_match_the_fixture() {
        let cases = fixture()["branchCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let input = case_input(case);
            assert_eq!(json!(ci_runs_branch_options(&input, case["repositoryId"].as_str())), case["expected"], "{}", case["name"]);
            assert_eq!(json!(ci_runs_repo_options(&input)), case["repoOptions"], "{}", case["name"]);
        }
    }

    #[test]
    fn running_jobs_match_the_fixture() {
        let cases = fixture()["runningJobsCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let runs: Vec<CiPageRun> = serde_json::from_value(case["input"]["runs"].clone()).unwrap();
            let jobs: Vec<CiPageJob> = serde_json::from_value(case["input"]["jobs"].clone()).unwrap();
            assert_eq!(json!(ci_running_jobs(&runs, &jobs)), case["expected"], "{}", case["name"]);
        }
    }

    /// #EXP-2658: the Needs you rows read only [`ci_needs_you_runs`], their
    /// jobs and the jobs the merge queue events name.
    #[test]
    fn needs_you_reads_only_its_runs() {
        let mut inputs: Vec<CiPageInput> =
            fixture()["badgeCases"].as_array().unwrap().iter().map(|case| serde_json::from_value(case["input"].clone()).unwrap()).collect();
        let mut mine = scenario();
        mine.sessions = mine.pull_requests.iter().filter_map(|pr| pr.root_session_id.clone()).map(|id| CiPageSession { id, user_id: mine.viewer_id.clone() }).collect();
        inputs.push(scenario());
        inputs.push(mine);
        for input in inputs {
            let runs: HashSet<String> = ci_needs_you_runs(&input).into_iter().map(str::to_string).collect();
            let named: HashSet<&str> = input.train_events.iter().filter_map(|event| event.ci_job_id.as_deref()).collect();
            let cut = CiPageInput {
                runs: input.runs.iter().filter(|run| runs.contains(&run.id)).cloned().collect(),
                jobs: input.jobs.iter().filter(|job| runs.contains(&job.run_id) || named.contains(job.id.as_str())).cloned().collect(),
                ..input.clone()
            };
            assert!(cut.runs.len() <= input.runs.len());
            assert_eq!(ci_needs_you(&cut), ci_needs_you(&input));
        }
    }
}
