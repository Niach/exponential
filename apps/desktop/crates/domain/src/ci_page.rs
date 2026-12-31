//! #EXP-2172 — THE CI PAGE, the pure half ×4
//! (`packages/domain-contract/fixtures/ci-page.json`; TS reference
//! `packages/domain-contract/src/ci-page.ts`): one root row after Devices
//! across every member team. #EXP-2665: ONE runs list ([`ci_runs`]) under
//! the Status, Repository, Branch and Event pickers; the run page's context
//! ([`ci_run_context`]) and the row's badge (the running jobs,
//! [`ci_running_jobs`]). The statuses are ci-run.json `runStatus`, the copy
//! is read off the fixtures (one source).

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ci_run::{ci_run_status_of, CiRunStatus};
use crate::merge_train::MERGE_TRAIN;

use crate::nav_badges::{CountBadgeTone, CountBadgeValue};
use crate::pr_checks::{checks_first_text, format_check_duration, ChecksFirst};

runtime_fixture! { const CI_PAGE_JSON = "ci-page.json"; }

/// ci-page.json as parsed once.
pub static CI_PAGE: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(CI_PAGE_JSON).expect("ci-page.json parses"));

/// ci-page.json `copy.<path>`.
pub fn copy(path: &str) -> &'static str {
    path.split('.').fold(&CI_PAGE["copy"], |value, key| &value[key]).as_str().unwrap_or_default()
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
    /// #EXP-2724: the stored outcome (`ci_runs.conclusion`; None while
    /// pending or unknown): a finished run needs no jobs.
    #[serde(default)]
    pub conclusion: Option<String>,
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
    /// #EXP-2994: its checks go first; `by` = the user who chose it.
    #[serde(default)]
    pub first: Option<ChecksFirst>,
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
    pub users: Vec<CiPageUser>,
    /// #EXP-2214: the merge queue's runs and history.
    #[serde(default)]
    pub trains: Vec<CiPageTrain>,
    #[serde(default)]
    pub train_events: Vec<CiPageTrainEvent>,
    #[serde(default)]
    pub now: String,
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

fn run_at(run: &CiPageRun) -> i64 {
    ms_of(run.started_at.as_deref()).or_else(|| ms_of(Some(&run.created_at))).unwrap_or(0)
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
        ci_run_status_of(&run.state, run.conclusion.as_deref(), self.0.get(run.id.as_str()).map(Vec::as_slice).unwrap_or(&[]))
    }
}

/// ci-page.json `statusTones`: THE status table (glyph, tone); running is
/// the one blue (`info`) mark.
pub fn status_tone(status: CiRunStatus) -> (&'static str, &'static str) {
    let entry = &CI_PAGE["statusTones"][status.id()];
    (entry["glyph"].as_str().unwrap_or_default(), entry["tone"].as_str().unwrap_or_default())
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
    let status_label = crate::repo_ci::copy(&format!("status.{}", status.id())).to_string();
    let phone_subtitle = identifier
        .iter()
        .cloned()
        .chain([repo.clone(), duration.clone().unwrap_or_else(|| if live { copy("waitingForRunner").to_string() } else { status_label.clone() })])
        .collect::<Vec<_>>()
        .join(" · ");
    CiRunListRow {
        id: run.id.clone(),
        status: status.id(),
        status_label,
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

/// A pick's option.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiOption {
    pub label: String,
    pub value: String,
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
    /// The duration, else its status label.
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
/// queued (a pull request that goes first leads, #EXP-2994), then finished,
/// newest first within each, ties by id.
fn runs_in_window(input: &CiPageInput) -> Vec<(&CiPageRun, CiRunStatus)> {
    let now = ms_of(Some(&input.now)).unwrap_or(0);
    let since = now - limit("recentDays") * 86_400_000;
    let jobs = JobIndex::new(&input.jobs);
    let mut out: Vec<(&CiPageRun, CiRunStatus, i64, bool)> = Vec::new();
    for run in &input.runs {
        let status = jobs.status(run);
        let at = run_at(run);
        if live_rank(status) == 2 && at < since {
            continue;
        }
        out.push((run, status, at, status == CiRunStatus::Queued && first_of(run, input).is_some()));
    }
    out.sort_by(|a, b| live_rank(a.1).cmp(&live_rank(b.1)).then_with(|| b.3.cmp(&a.3)).then_with(|| b.2.cmp(&a.2)).then_with(|| a.0.id.cmp(&b.0.id)));
    out.into_iter().map(|(run, status, ..)| (run, status)).collect()
}

/// #EXP-2994: how its pull request goes first (our own runs only).
fn first_of<'a>(run: &CiPageRun, input: &'a CiPageInput) -> Option<&'a ChecksFirst> {
    if ci_source(&run.provider) == CiSource::Github {
        return None;
    }
    let id = run.pull_request_id.as_deref()?;
    input.pull_requests.iter().find(|pr| pr.id == id)?.first.as_ref()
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
        // #EXP-2994: a waiting run whose pull request goes first says so.
        let first = first_of(run, input).filter(|_| status == CiRunStatus::Queued);
        let meta = row.duration.clone().unwrap_or_else(|| match first {
            Some(first) => {
                let by = first.by.as_deref().and_then(|id| input.users.iter().find(|user| user.id == id));
                checks_first_text(by.map(|user| user.name.as_str()))
            }
            None => row.status_label.clone(),
        });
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

    #[test]
    fn kind_filters_match_the_copy() {
        let ids: Vec<&str> = CI_KIND_FILTERS.iter().map(|kind| kind_filter_id(*kind)).collect();
        assert_eq!(ids, ["all", "pull_request", "train", "release", "branch"]);
        for kind in CI_KIND_FILTERS {
            assert!(!copy(&format!("runs.events.{}", kind_filter_id(kind))).is_empty());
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

}
