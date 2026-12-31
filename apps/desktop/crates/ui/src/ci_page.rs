//! #EXP-2172 — THE CI PAGE on the desktop, genUI catalog only (SAME LOOK
//! ×4): `fixtures/ci-page.json` (what), `fixtures/ci-page-view.json` (the
//! tree, node for node web's `apps/web/src/lib/ci-page-view.ts`), view `ci`,
//! [`crate::navigation::Screen::Ci`]: one root row after Devices across every
//! member team. #EXP-2665 (Danny 2026-12-09, "just like in github"): the page
//! is ONE Toolbar of pickers (Status, Repository, Branch, Event) over ONE
//! List of runs (running, queued, finished newest first; `ci_runs`); no tabs,
//! no Needs you, no runner chip. The repo page's Runs tab is the same tree
//! for its one repository ([`runs_tree`] with `repository_id`). The rules
//! are `domain::ci_page`'s; this file lays the page out and maps its events.
//!
//! DATA, all synced: `ci_runs` + `ci_jobs` (ours and GitHub Actions),
//! `pull_requests` (a run's title), the repositories (name + default
//! branch), the users and the merge queue's `merge_trains` (a batch title).

use std::rc::Rc;

use eui_gpui::host::ActionEvent;
use eui_gpui::view::SurfaceView;
use gpui::{App, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window};
use serde_json::{json, Value};
use sync::Store;

use domain::ci_page::{
    self as model, CiPageInput, CiPageJob, CiPagePr, CiPageRepo, CiPageRun, CiPageTrain, CiPageTrainEvent, CiPageUser, CiRunKind, CiRunsFilter,
    CiRunsRow, CiRunsStatus,
};
use domain::nav_badges::CountBadgeValue;

// ---------------------------------------------------------------------------
// The tree (ci-page-view.json `runsCases`)
// ---------------------------------------------------------------------------

/// The page's events (web `CI_PAGE_EVENTS`); the pickers carry their
/// `value` (`all` = none).
pub(crate) const EVENT_STATUS: &str = "ci-filter-status";
pub(crate) const EVENT_REPOSITORY: &str = "ci-filter-repo";
pub(crate) const EVENT_BRANCH: &str = "ci-filter-branch";
pub(crate) const EVENT_EVENT: &str = "ci-filter-event";
/// A run row's press, context `run`.
pub(crate) const EVENT_OPEN_RUN: &str = "ci-open-run";
/// A pull request's press (the run page's What happened), context `pr`.
pub(crate) const EVENT_OPEN_PR: &str = "ci-open-pr";

/// The page's own state (web `CiRunsState`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct RunsState {
    pub filter: CiRunsFilter,
    pub phone: bool,
    /// The repo page: its one repository (no repository picker).
    pub repository_id: Option<String>,
}

impl RunsState {
    /// A picker's change (`ci-filter-*`, payload `value`); false = not a
    /// picker's event or no value (eUI's Select fires `change {open}` on
    /// open/close).
    pub(crate) fn pick(&mut self, event: &ActionEvent) -> bool {
        let Some(value) = event_value(event) else { return false };
        let some = |value: String| (value != "all").then_some(value);
        match event.name.as_str() {
            EVENT_STATUS => self.filter.status = CiRunsStatus::parse(&value),
            EVENT_REPOSITORY => {
                self.filter.repository_id = some(value);
                // A branch of another repository would match nothing.
                self.filter.branch = None;
            }
            EVENT_BRANCH => self.filter.branch = some(value),
            EVENT_EVENT => self.filter.event = CiRunKind::parse(&value),
            _ => return false,
        }
        true
    }
}

fn relative(value: &str) -> Value {
    json!({"@call": "formatRelativeTime", "args": {"value": value}})
}

fn open_run(run: &str) -> Value {
    json!({"press": {"event": {"name": EVENT_OPEN_RUN, "context": {"run": run}}}})
}

fn glyph(id: &str, name: &str, tone: &str) -> Value {
    json!({"id": id, "component": "Icon", "props": {"name": name, "tone": tone, "size": "sm"}})
}

/// One run (web `runsRow`): the status glyph, the title, `repo · ref ·
/// trigger · workflow` and `duration · age` trailing; phones `repo · ref ·
/// age` with the duration as the Row's meta.
fn runs_row(row: &CiRunsRow, phone: bool) -> Value {
    let id = format!("{}.{}", model::test_id("runsRow"), row.row.id);
    let leading = glyph(&format!("{id}.glyph"), row.row.glyph, row.row.tone);
    let age = relative(&row.row.at);
    if phone {
        return json!({
            "id": id,
            "component": "Row",
            "props": {
                "title": row.row.title,
                "subtitle": {"@call": "fill", "args": {"template": "{detail} · {age}", "params": {"detail": row.phone_detail, "age": age}}},
                "meta": row.meta,
                "pressable": true,
            },
            "slots": {"leading": leading},
            "on": open_run(&row.row.id),
        });
    }
    json!({
        "id": id,
        "component": "Row",
        "props": {"title": row.row.title, "subtitle": row.detail, "pressable": true},
        "slots": {
            "leading": leading,
            "trailing": {
                "id": format!("{id}.meta"),
                "component": "Text",
                "props": {"text": {"@call": "fill", "args": {"template": "{meta} · {age}", "params": {"meta": row.meta, "age": age}}}, "variant": "muted"},
            },
        },
        "on": open_run(&row.row.id),
    })
}

fn options(items: Vec<model::CiOption>) -> Value {
    json!(items)
}

/// The pickers (web `runsFilters`): Status, Repository (not on the repo
/// page), Branch, Event.
fn runs_filters(input: &CiPageInput, state: &RunsState) -> Value {
    let id = model::test_id;
    let picker = |id: &str, label: &str, value: &str, options: Value, event: &str| {
        json!({
            "id": id,
            "component": "Select",
            "props": {"name": id, "label": label, "triggerVariant": "button", "value": value, "options": options},
            "on": {"change": {"event": {"name": event}}},
        })
    };
    let label = |key: &str| model::copy(&format!("runs.filterLabels.{key}"));
    let fixed = state.repository_id.as_deref();
    let statuses: Vec<Value> = model::CI_RUNS_STATUSES.iter().map(|status| json!({"label": status.label(), "value": status.id()})).collect();
    let mut children = vec![picker(id("statusFilter"), label("status"), state.filter.status.id(), json!(statuses), EVENT_STATUS)];
    if fixed.is_none() {
        children.push(picker(
            id("repoFilter"),
            label("repository"),
            state.filter.repository_id.as_deref().unwrap_or("all"),
            options(model::ci_runs_repo_options(input)),
            EVENT_REPOSITORY,
        ));
    }
    children.push(picker(
        id("branchFilter"),
        label("branch"),
        state.filter.branch.as_deref().unwrap_or("all"),
        options(model::ci_runs_branch_options(input, fixed.or(state.filter.repository_id.as_deref()))),
        EVENT_BRANCH,
    ));
    let events: Vec<Value> = model::CI_KIND_FILTERS
        .iter()
        .map(|kind| json!({"label": model::copy(&format!("runs.events.{}", model::kind_filter_id(*kind))), "value": model::kind_filter_id(*kind)}))
        .collect();
    children.push(picker(id("eventFilter"), label("event"), model::kind_filter_id(state.filter.event), json!(events), EVENT_EVENT));
    json!({"id": id("runsFilters"), "component": "Toolbar", "children": children})
}

/// THE CI page and the repo page's Runs tab (web `ciRunsTree`): the
/// pickers over the runs (or the EmptyState).
pub(crate) fn runs_tree(input: &CiPageInput, state: &RunsState) -> Value {
    let id = model::test_id;
    let fixed = state.repository_id.is_some();
    let mut filter = state.filter.clone();
    if let Some(repository_id) = &state.repository_id {
        filter.repository_id = Some(repository_id.clone());
    }
    let rows = model::ci_runs(input, &filter);
    let list = if rows.is_empty() {
        let title = if state.filter.narrowed(fixed) { model::copy("runs.filtered") } else { model::copy("runs.empty") };
        json!({"id": id("runsList"), "component": "EmptyState", "props": {"icon": "nav-ci", "title": title, "size": "list"}})
    } else {
        json!({"id": id("runsList"), "component": "List", "props": {"divided": true}, "children": rows.iter().map(|row| runs_row(row, state.phone)).collect::<Vec<_>>()})
    };
    json!({
        "id": id("page"),
        "component": "Stack",
        "props": {"direction": "vertical", "gap": "md", "align": "stretch"},
        "children": [runs_filters(input, state), list],
    })
}

// ---------------------------------------------------------------------------
// The data
// ---------------------------------------------------------------------------

/// #EXP-2214: the synced repositories as the page reads them (the name and
/// the default branch: a push to it is a release run).
pub(crate) fn page_repos(cx: &App) -> Vec<CiPageRepo> {
    let Some(store) = Store::try_global(cx) else { return Vec::new() };
    store
        .collections()
        .repositories
        .read(cx)
        .iter()
        .map(|repo| CiPageRepo {
            id: repo.id.clone(),
            full_name: repo.full_name.clone(),
            default_branch: repo.default_branch_override.clone().or_else(|| repo.default_branch.clone()),
        })
        .collect()
}

/// A repository's full name when synced.
pub(crate) fn repo_full_name(repository_id: &str, cx: &mut App) -> Option<String> {
    Store::try_global(cx)?.collections().repository(repository_id, cx).map(|repo| repo.full_name)
}

/// A synced timestamp (Postgres' `2026-11-26 12:03:05.335+00`) as the ISO
/// instant the catalog's `formatRelativeTime` reads (web hands it a `Date`).
pub(crate) fn iso_instant(text: &str) -> String {
    domain::instant::parse_instant(text)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(|| text.to_string())
}

/// A synced `ci_runs` row as the page's run.
pub(crate) fn page_run(run: &domain::rows::CiRunRow) -> CiPageRun {
    CiPageRun {
        id: run.id.clone(),
        repository_id: run.repository_id.clone().unwrap_or_default(),
        number: run.number.unwrap_or_default(),
        name: run.name.clone(),
        sha: run.sha.clone(),
        r#ref: run.r#ref.clone(),
        trigger: run.trigger.clone().unwrap_or_default(),
        state: run.state.clone(),
        pull_request_id: run.pull_request_id.clone(),
        created_by_user_id: run.created_by_user_id.clone(),
        provider: run.provider.clone().unwrap_or_else(|| "exponential".into()),
        started_at: run.started_at.as_deref().map(iso_instant),
        completed_at: run.completed_at.as_deref().map(iso_instant),
        created_at: run.created_at.as_deref().map(iso_instant).unwrap_or_default(),
        title: run.title.clone().filter(|title| !title.is_empty()),
        merge_train_id: run.merge_train_id.clone(),
        conclusion: run.conclusion.clone(),
    }
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// A synced `pull_requests` row as the page's PR.
pub(crate) fn page_pr(pr: &domain::rows::PullRequestRow) -> CiPagePr {
    CiPagePr {
        id: pr.id.clone(),
        number: pr.number.unwrap_or_default(),
        title: pr.title.clone().unwrap_or_default(),
        repository_id: pr.repository_id.clone().unwrap_or_default(),
        root_session_id: pr.root_session_id.clone(),
        base: pr.base.clone().unwrap_or_default(),
        state: pr.state.clone().unwrap_or_default(),
        merge_state: pr.merge_state.clone(),
        merge_wait: pr.merge_wait.clone(),
        merge_hold: pr.merge_hold.clone(),
        merge_now: pr.merge_now.unwrap_or(false),
        first: pr.checks_first_at.as_ref().map(|_| domain::pr_checks::ChecksFirst { by: pr.checks_first_by.clone() }),
        merge_attempts: pr.merge_attempts.unwrap_or_default(),
        merge_position: pr.merge_position,
        merge_train_id: pr.merge_train_id.clone(),
    }
}

/// A synced `merge_trains` row as the page's train.
pub(crate) fn page_train(train: &domain::rows::MergeTrainRow) -> CiPageTrain {
    let nested = |value: Option<&Value>| -> Vec<Vec<String>> {
        value.and_then(Value::as_array).map(|units| units.iter().map(|unit| string_list(Some(unit))).collect()).unwrap_or_default()
    };
    CiPageTrain {
        id: train.id.clone(),
        repository_id: train.repository_id.clone(),
        base: train.base.clone(),
        base_sha: train.base_sha.clone(),
        units: nested(train.units.as_ref()),
        state: train.state.clone(),
        attempt: train.attempt.unwrap_or_default(),
        bisect_of: train.bisect_of.clone(),
        pending: train
            .pending
            .as_ref()
            .and_then(Value::as_array)
            .map(|halves| halves.iter().map(|half| nested(Some(half))).collect())
            .unwrap_or_default(),
        untested: train.untested.unwrap_or(false),
        tested_sha: train.tested_sha.clone(),
        created_at: train.created_at.as_deref().map(iso_instant).unwrap_or_default(),
        finished_at: train.finished_at.as_deref().map(iso_instant),
    }
}

/// A synced `merge_train_events` row as the page's history row.
pub(crate) fn page_train_event(event: &domain::rows::MergeTrainEventRow) -> CiPageTrainEvent {
    CiPageTrainEvent {
        id: event.id.clone(),
        repository_id: event.repository_id.clone(),
        pull_request_id: event.pull_request_id.clone(),
        merge_train_id: event.merge_train_id.clone(),
        kind: event.kind.clone(),
        base: event.base.clone(),
        attempt: event.attempt.unwrap_or_default(),
        reason: event.reason.clone(),
        checks: string_list(event.checks.as_ref()),
        ci_job_id: event.ci_job_id.clone(),
        job_url: event.job_url.clone(),
        files: string_list(event.files.as_ref()),
        sha: event.sha.clone(),
        by_user_id: event.by_user_id.clone(),
        created_at: event.created_at.as_deref().map(iso_instant).unwrap_or_default(),
    }
}

/// A synced `ci_jobs` row as the page's job.
pub(crate) fn page_job(job: &domain::rows::CiJobRow) -> CiPageJob {
    CiPageJob {
        id: job.id.clone(),
        run_id: job.run_id.clone(),
        check: job.check.clone(),
        status: job.status.clone(),
        conclusion: job.conclusion.clone(),
        runs_on: string_list(job.runs_on.as_ref()),
        runner_device_id: job.runner_device_id.clone(),
        provider: job.provider.clone().unwrap_or_else(|| "exponential".into()),
    }
}

/// Every synced row the runs list under `filter` reads, as [`CiPageInput`]
/// (`None` = no store).
pub(crate) fn live_input(filter: &CiRunsFilter, cx: &App) -> Option<CiPageInput> {
    runs_input(page_repos(cx), None, filter, cx)
}

/// [`live_input`] over the given `repos`; #EXP-2652: `only` = the runs of
/// that repository alone (its page shows no other's). #EXP-2658: every run,
/// but only the jobs the list under `filter` reads ([`cut_to_runs_list`]),
/// by the run index.
pub(crate) fn runs_input(repos: Vec<CiPageRepo>, only: Option<&str>, filter: &CiRunsFilter, cx: &App) -> Option<CiPageInput> {
    let store = Store::try_global(cx)?;
    let collections = store.collections().clone();
    let runs: Vec<CiPageRun> = match only {
        None => collections.ci_runs.read(cx).iter().map(page_run).collect(),
        Some(repository_id) => collections.ci_runs.read(cx).iter().filter(|run| run.repository_id.as_deref() == Some(repository_id)).map(page_run).collect(),
    };
    let pull_requests: Vec<CiPagePr> = collections.pull_requests.read(cx).iter().map(page_pr).collect();
    let trains: Vec<CiPageTrain> = collections.merge_trains.read(cx).iter().map(page_train).collect();
    let users: Vec<CiPageUser> = collections
        .users
        .read(cx)
        .iter()
        .map(|user| CiPageUser {
            id: user.id.clone(),
            name: user.name.clone().filter(|name| !name.is_empty()).unwrap_or_else(|| domain::rows::member_fallback_label(&user.id)),
            image: user.image.clone().filter(|image| !image.is_empty()),
        })
        .collect();
    let now = crate::exponential_ui_host::now_iso();
    let mut input = CiPageInput { runs, repos, pull_requests, users, trains, now, ..Default::default() };
    let job_rows = collections.ci_jobs.read(cx);
    cut_to_runs_list(&mut input, filter, |run| job_rows.in_group(run).map(page_job).collect());
    Some(input)
}

/// #EXP-2658: `input`'s jobs (none yet) = those of the runs whose status
/// the runs list under `filter` reads: a run's jobs decide its status only
/// while it is not `success` (ci-run.json `runStatus`), and only a pending
/// run's (running or queued: the order, the window) or a shown row's (its
/// glyph) matter, every unfinished-and-not-green one's under a failed or
/// cancelled filter (Failed or Cancelled). The same list, without mapping
/// and indexing every job on each CI write.
pub(crate) fn cut_to_runs_list(input: &mut CiPageInput, filter: &CiRunsFilter, run_jobs: impl Fn(&str) -> Vec<CiPageJob>) {
    let by_status = matches!(filter.status, model::CiRunsStatus::Failed | model::CiRunsStatus::Cancelled);
    let deciding: std::collections::HashSet<String> =
        input.runs.iter().filter(|run| run.state == "pending" || (by_status && run.state != "success")).map(|run| run.id.clone()).collect();
    input.jobs = deciding.iter().flat_map(|run| run_jobs(run)).collect();
    let shown: Vec<String> = model::ci_runs(input, filter).into_iter().map(|row| row.row.id).collect();
    let unfinished: std::collections::HashSet<&str> = input.runs.iter().filter(|run| run.state != "success").map(|run| run.id.as_str()).collect();
    let more: Vec<CiPageJob> =
        shown.iter().filter(|id| !deciding.contains(*id) && unfinished.contains(id.as_str())).flat_map(|run| run_jobs(run)).collect();
    input.jobs.extend(more);
    #[cfg(test)]
    RUNS_LIST_JOBS.with(|count| count.set(count.get() + input.jobs.len()));
}

#[cfg(test)]
thread_local! {
    /// #EXP-2665: the badge's derives and the jobs they read (the gate).
    static BADGE_DERIVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static BADGE_JOBS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// #EXP-2658: the jobs a runs list's input read.
    static RUNS_LIST_JOBS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The sidebar row's badge (nav-badges.json destination `ci`).
///
/// #EXP-2665: `ci_running_jobs`, the in-progress jobs of the pending runs,
/// `muted`, none at 0. #PERF-19: the rail asks on every frame: memoised per
/// write to the runs or the jobs, and reading only the pending runs' jobs
/// (the `ci_jobs` run index), never every job of the account.
pub(crate) fn ci_badge(cx: &mut App) -> CountBadgeValue {
    type Key = ([gpui::EntityId; 2], [u64; 2]);
    thread_local! {
        static MEMO: std::cell::RefCell<Option<(Key, CountBadgeValue)>> = const { std::cell::RefCell::new(None) };
    }
    let Some(store) = Store::try_global(cx) else { return CountBadgeValue::default() };
    let c = store.collections();
    let key: Key = ([c.ci_runs.entity_id(), c.ci_jobs.entity_id()], [c.ci_runs.read(cx).revision(), c.ci_jobs.read(cx).revision()]);
    if let Some(badge) = MEMO.with(|memo| memo.borrow().as_ref().filter(|(at, _)| *at == key).map(|(_, badge)| *badge)) {
        return badge;
    }
    #[cfg(test)]
    BADGE_DERIVES.with(|count| count.set(count.get() + 1));
    let jobs = c.ci_jobs.read(cx);
    let statuses: Vec<&str> =
        c.ci_runs.read(cx).iter().filter(|run| run.state == "pending").flat_map(|run| jobs.in_group(&run.id)).map(|job| job.status.as_str()).collect();
    #[cfg(test)]
    BADGE_JOBS.with(|count| count.set(count.get() + statuses.len()));
    let badge = model::ci_running_jobs_of(statuses);
    MEMO.with(|memo| *memo.borrow_mut() = Some((key, badge)));
    badge
}

// ---------------------------------------------------------------------------
// The view
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Live,
    /// ci-page.json `scenario` (the shot).
    Specimen,
}

/// THE CI page.
pub(crate) struct CiPageView {
    source: Source,
    state: RunsState,
    view: Entity<SurfaceView>,
    last: Value,
    /// #EXP-2441: what the last tree was built from. A render with the same
    /// inputs (a row's hover, the page's scroll, a frame the window asked
    /// for) reuses it: the build reads every run and job.
    built: Option<(TreeKey, bool)>,
    scroll: gpui::ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

/// #EXP-2441: everything [`runs_tree`] reads: the page's state, each synced
/// table's revision and the clock's second (a running row's duration).
#[derive(Clone, PartialEq)]
struct TreeKey {
    state: RunsState,
    revisions: Vec<u64>,
    second: i64,
}

/// #EXP-2441: the revision of every synced table [`runs_input`] reads
/// (empty = no store).
pub(crate) fn synced_revisions(cx: &App) -> Vec<u64> {
    let Some(store) = Store::try_global(cx) else { return Vec::new() };
    let c = store.collections();
    vec![
        c.ci_runs.read(cx).revision(),
        c.ci_jobs.read(cx).revision(),
        c.pull_requests.read(cx).revision(),
        c.merge_trains.read(cx).revision(),
        c.users.read(cx).revision(),
        c.repositories.read(cx).revision(),
    ]
}

fn tree_key(source: Source, state: &RunsState, cx: &App) -> TreeKey {
    let revisions = if source == Source::Live { synced_revisions(cx) } else { Vec::new() };
    TreeKey { state: state.clone(), revisions, second: chrono::Utc::now().timestamp() }
}

impl CiPageView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(Source::Live, window, cx)
    }

    /// ci-page.json `scenario`, no server.
    pub(crate) fn specimen(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(Source::Specimen, window, cx)
    }

    fn build(source: Source, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        let on_action: Rc<dyn Fn(ActionEvent, &mut App)> = Rc::new(move |event, cx| {
            let _ = weak.update(cx, |this, cx| this.on_action(event, cx));
        });
        let view = crate::ci_run::mount(&format!("ci-page-{}", cx.entity_id()), on_action, window, cx);
        let mut subscriptions = Vec::new();
        if source == Source::Live {
            if let Some(store) = Store::try_global(cx) {
                let collections = store.collections().clone();
                subscriptions.push(cx.observe(&collections.ci_runs, |_, _, cx| cx.notify()));
                subscriptions.push(cx.observe(&collections.ci_jobs, |_, _, cx| cx.notify()));
                subscriptions.push(cx.observe(&collections.pull_requests, |_, _, cx| cx.notify()));
                subscriptions.push(cx.observe(&collections.repositories, |_, _, cx| cx.notify()));
                subscriptions.push(cx.observe(&collections.merge_trains, |_, _, cx| cx.notify()));
            }
        }
        Self { source, state: RunsState::default(), view, last: Value::Null, built: None, scroll: gpui::ScrollHandle::new(), _subscriptions: subscriptions }
    }

    fn on_action(&mut self, event: ActionEvent, cx: &mut Context<Self>) {
        if self.state.pick(&event) {
            cx.notify();
        } else if self.source == Source::Live {
            on_shared_action(&event, cx);
        }
    }

    fn input(&self, cx: &mut Context<Self>) -> Option<CiPageInput> {
        match self.source {
            Source::Specimen => Some(model::scenario()),
            Source::Live => live_input(&self.state.filter, cx),
        }
    }
}

/// A change's `value` (Select, Segmented, Menu).
pub(crate) fn event_value(event: &ActionEvent) -> Option<String> {
    event.payload.as_ref().and_then(|payload| payload["value"].as_str()).map(str::to_string)
}

/// The runs trees' shared events (the CI page and the repo page's Runs
/// tab): a run row opens the run page. False = not one of them.
pub(crate) fn on_shared_action(event: &ActionEvent, cx: &mut App) -> bool {
    if event.name != EVENT_OPEN_RUN {
        return false;
    }
    let run = event.context["run"].as_str().map(str::to_string).or_else(|| event.payload.as_ref().and_then(|payload| payload["id"].as_str()).map(str::to_string));
    if let Some(run_id) = run {
        crate::navigation::on_active_window(cx, move |window, cx| {
            crate::navigation::navigate(window, cx, crate::navigation::Screen::CiRun { run_id, job: None });
        });
    }
    true
}

impl Render for CiPageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "CiPageView").entered();
        let key = tree_key(self.source, &self.state, cx);
        if self.built.as_ref().is_none_or(|(built, _)| *built != key) {
            let _span = tracing::trace_span!("ci_page.build").entered();
            let input = self.input(cx);
            let tree = input
                .as_ref()
                .map(|input| runs_tree(input, &self.state))
                .unwrap_or_else(|| json!({"id": model::test_id("page"), "component": "Skeleton", "props": {"rows": 6}}));
            crate::ci_run::show(&self.view, &mut self.last, tree, cx);
            self.built = Some((key, input.is_some()));
        }
        if self.built.as_ref().is_some_and(|(_, has)| *has) {
            crate::tab_probe::content("ci", window);
        }
        // #EXP-2169 ("one look"): the device page's column and entity heading
        // (`nav-ci` + "CI"); #EXP-2665: no tabs, the runs under it.
        let heading = crate::scroll_pane::page_heading(gpui_component::Icon::new(crate::icons::registry::NAV_CI), model::copy("title").into(), cx);
        let column = gpui_component::v_flex().gap_6().child(crate::controls::web_rem(heading)).child(self.view.clone());
        crate::scroll_pane::page_scaffold("ci-page", &self.scroll, column, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW_FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/ci-page-view.json");

    fn normalized(value: &Value) -> Value {
        match value {
            Value::Number(number) => json!(number.as_f64().unwrap_or_default()),
            Value::Array(items) => Value::Array(items.iter().map(normalized).collect()),
            Value::Object(map) => Value::Object(map.iter().map(|(key, value)| (key.clone(), normalized(value))).collect()),
            other => other.clone(),
        }
    }

    fn first_drift(path: &str, got: &Value, want: &Value) -> Option<String> {
        match (got, want) {
            (Value::Object(a), Value::Object(b)) => {
                let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
                keys.sort();
                keys.dedup();
                keys.into_iter().find_map(|key| {
                    first_drift(&format!("{path}.{key}"), a.get(key).unwrap_or(&Value::Null), b.get(key).unwrap_or(&Value::Null))
                })
            }
            (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
                a.iter().zip(b).enumerate().find_map(|(index, (a, b))| first_drift(&format!("{path}[{index}]"), a, b))
            }
            (a, b) if a == b => None,
            (a, b) => Some(format!("{path}: desktop {a} ≠ web {b}")),
        }
    }

    fn world(name: &str) -> CiPageInput {
        let mut input = model::scenario();
        if name == "empty" {
            input.runs.clear();
            input.jobs.clear();
            input.pull_requests.clear();
            input.trains.clear();
            input.train_events.clear();
        }
        input
    }

    /// #EXP-2665: ci-page-view.json `runsCases` — THE runs list node for
    /// node as web builds it (the CI page, the repo page's Runs tab).
    #[test]
    fn the_runs_replay_ci_page_view() {
        let fixture: Value = serde_json::from_str(VIEW_FIXTURE).unwrap();
        let cases = fixture["runsCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        assert!(cases.iter().any(|case| case["repositoryId"].is_string()), "the repo page's Runs tab cases");
        for case in cases {
            let state = RunsState {
                filter: serde_json::from_value(case["filter"].clone()).unwrap(),
                phone: case["phone"].as_bool() == Some(true),
                repository_id: case["repositoryId"].as_str().map(str::to_string),
            };
            let got = normalized(&runs_tree(&world(case["world"].as_str().unwrap()), &state));
            if let Some(drift) = first_drift("", &got, &normalized(&case["tree"])) {
                panic!("{}: {drift}", case["name"]);
            }
        }
    }

    /// #EXP-2658: the runs list over the input cut to the jobs it reads
    /// (`cut_to_runs_list`) is the list over every job: every runsCase, every
    /// status filter, and a long history (the scenario 60 times over the
    /// window, past `limits.runsList`), where it reads a fraction of the jobs.
    #[test]
    fn the_runs_list_reads_only_its_jobs() {
        let fixture: Value = serde_json::from_str(VIEW_FIXTURE).unwrap();
        let mut states: Vec<(String, RunsState)> = fixture["runsCases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|case| {
                let state = RunsState {
                    filter: serde_json::from_value(case["filter"].clone()).unwrap(),
                    phone: case["phone"].as_bool() == Some(true),
                    repository_id: case["repositoryId"].as_str().map(str::to_string),
                };
                (case["world"].as_str().unwrap().to_string(), state)
            })
            .collect();
        for status in model::CI_RUNS_STATUSES {
            for world in ["scenario", "long"] {
                let filter = CiRunsFilter { status, ..Default::default() };
                states.push((world.to_string(), RunsState { filter: filter.clone(), phone: false, repository_id: None }));
                states.push((world.to_string(), RunsState { filter, phone: true, repository_id: Some("repo-engine".into()) }));
            }
        }
        let shifted = |at: &str, hours: i64| {
            chrono::DateTime::parse_from_rfc3339(at).map(|at| (at - chrono::Duration::hours(hours)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)).unwrap_or_else(|_| at.to_string())
        };
        let mut long = world("scenario");
        let (runs, jobs) = (long.runs.clone(), long.jobs.clone());
        for k in 1..=60 {
            for run in &runs {
                let mut old = run.clone();
                old.id = format!("{}-h{k}", run.id);
                old.created_at = shifted(&run.created_at, 3 * k);
                old.started_at = run.started_at.as_deref().map(|at| shifted(at, 3 * k));
                old.completed_at = run.completed_at.as_deref().map(|at| shifted(at, 3 * k));
                // An old run is finished: green, or red on its jobs.
                if old.state == "pending" {
                    old.state = if k % 2 == 0 { "success" } else { "failure" }.into();
                }
                long.runs.push(old);
            }
            long.jobs.extend(jobs.iter().map(|job| CiPageJob { id: format!("{}-h{k}", job.id), run_id: format!("{}-h{k}", job.run_id), ..job.clone() }));
        }
        let mut long_checked = 0;
        for (name, state) in states {
            let whole = if name == "long" { long.clone() } else { world(&name) };
            let mut filter = state.filter.clone();
            if let Some(repository_id) = &state.repository_id {
                filter.repository_id = Some(repository_id.clone());
            }
            let mut cut = whole.clone();
            cut.jobs.clear();
            RUNS_LIST_JOBS.with(|count| count.set(0));
            cut_to_runs_list(&mut cut, &filter, |run| whole.jobs.iter().filter(|job| job.run_id == run).cloned().collect());
            if name == "long" && !matches!(filter.status, CiRunsStatus::Failed | CiRunsStatus::Cancelled) {
                long_checked += 1;
                let read = RUNS_LIST_JOBS.with(|count| count.get());
                assert!(read * 2 < whole.jobs.len(), "{filter:?}: read {read} of {} jobs", whole.jobs.len());
            }
            let got = normalized(&runs_tree(&cut, &state));
            if let Some(drift) = first_drift("", &got, &normalized(&runs_tree(&whole, &state))) {
                panic!("{name} {filter:?} phone={}: {drift}", state.phone);
            }
        }
        assert!(long_checked > 0, "a history past the cap");
    }

    #[test]
    fn every_fixture_tree_mounts() {
        let fixture: Value = serde_json::from_str(VIEW_FIXTURE).unwrap();
        for case in fixture["runsCases"].as_array().unwrap() {
            let nested: eui_core::NestedNode = serde_json::from_value(case["tree"].clone()).expect("a nested node");
            let mut surface = eui_core::surface::Surface::new("ci", Default::default());
            let outcome = surface.set_nested(nested);
            let errors: Vec<_> = outcome.issues.iter().filter(|issue| format!("{issue:?}").contains("nknown")).collect();
            assert!(errors.is_empty(), "{errors:?}");
        }
    }

    /// The pickers move the filter; picking another repository drops a
    /// branch of the last one; a Select's open/close (no value) moves nothing.
    #[test]
    fn the_pickers_move_the_filter() {
        let event = |name: &str, value: Option<&str>| ActionEvent {
            surface_id: "ci".into(),
            event: "change".into(),
            name: name.to_string(),
            component_id: name.to_string(),
            context: json!({}),
            payload: value.map(|value| json!({"value": value})),
            user_message: None,
        };
        let mut state = RunsState::default();
        assert!(state.pick(&event(EVENT_BRANCH, Some("main"))));
        assert!(state.pick(&event(EVENT_STATUS, Some("failed"))));
        assert!(state.pick(&event(EVENT_EVENT, Some("train"))));
        assert_eq!((state.filter.status, state.filter.branch.as_deref(), state.filter.event), (CiRunsStatus::Failed, Some("main"), Some(CiRunKind::Train)));
        assert!(state.pick(&event(EVENT_REPOSITORY, Some("repo-engine"))));
        assert_eq!((state.filter.repository_id.as_deref(), state.filter.branch.as_deref()), (Some("repo-engine"), None));
        assert!(state.pick(&event(EVENT_EVENT, Some("all"))));
        assert_eq!(state.filter.event, None);
        assert!(!state.pick(&event(EVENT_STATUS, None)));
        assert!(!state.pick(&event(EVENT_OPEN_RUN, Some("x"))));
    }

    /// #EXP-2441: a render with nothing new (a row's hover, the page's
    /// scroll, a frame another view asked for) reuses the built tree; a
    /// synced change builds it again.
    #[gpui::test]
    fn a_render_with_the_same_inputs_reuses_the_tree(cx: &mut gpui::TestAppContext) {
        let (spans, _spans) = crate::span_clock::SpanClock::install();
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            crate::init(cx);
            let store = Store::open(cx, None, None);
            cx.set_global(store);
        });
        let (view, vcx) = cx.add_window_view(|window, cx| CiPageView::new(window, cx));
        vcx.run_until_parked();
        let builds = || spans.entries("ci_page.build");
        let first = builds();
        assert!(first >= 1, "the first render builds");
        for _ in 0..5 {
            view.update(vcx, |_, cx| cx.notify());
            vcx.run_until_parked();
        }
        // The clock's second may tick once meanwhile (a running row's duration).
        assert!(builds() <= first + 1, "renders with the same inputs built {} times", builds() - first);
        let settled = builds();
        vcx.update(|_, cx| {
            let runs = Store::global(cx).collections().ci_runs.clone();
            runs.update(cx, |runs, cx| {
                let row: domain::rows::CiRunRow = serde_json::from_value(json!({"id": "run1", "name": "test", "sha": "abc", "state": "running"})).unwrap();
                runs.seed(sync::ShapeRow::key(&row), row);
                cx.notify();
            });
        });
        vcx.run_until_parked();
        assert!(builds() > settled, "a synced run builds the tree again");
    }

    /// #EXP-2665: a session write (an agent turn) builds nothing: the runs
    /// read no session.
    #[gpui::test]
    fn an_agent_turn_does_not_rebuild_the_tree(cx: &mut gpui::TestAppContext) {
        let (spans, _spans) = crate::span_clock::SpanClock::install();
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            crate::init(cx);
            let store = Store::open(cx, None, None);
            cx.set_global(store);
        });
        let session = |id: &str, title: &str| -> domain::rows::SessionRow {
            serde_json::from_value(json!({"id": id, "team_id": "t0", "root_id": id, "user_id": "u1", "status": "idle", "title": title, "created_at": "2026-12-01T00:00:00Z", "updated_at": "2026-12-01T00:00:00Z"})).unwrap()
        };
        let (view, vcx) = cx.add_window_view(|window, cx| CiPageView::new(window, cx));
        vcx.run_until_parked();
        let builds = || spans.entries("ci_page.build");
        let settled = builds();
        for k in 0..3 {
            vcx.update(|_, cx| {
                let sessions = Store::global(cx).collections().sessions.clone();
                sessions.update(cx, |sessions, cx| {
                    let row = session("s1", &format!("Turn {k}"));
                    sessions.seed(sync::ShapeRow::key(&row), row);
                    cx.notify();
                });
            });
            view.update(vcx, |_, cx| cx.notify());
            vcx.run_until_parked();
        }
        // The clock's second may tick once meanwhile (a running row's duration).
        assert!(builds() <= settled + 1, "agent turns built the tree {} times", builds() - settled);
    }

    /// #EXP-2665: the sidebar's CI badge = the in-progress jobs of the
    /// pending runs (muted, none at 0), derived once per CI write and
    /// reading only the pending runs' jobs (the run index), never every job.
    #[gpui::test]
    fn the_badge_counts_running_jobs_of_pending_runs_only(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            crate::init(cx);
            let store = Store::open(cx, None, None);
            cx.set_global(store);
        });
        fn seed<T: sync::ShapeRow>(collection: &gpui::Entity<sync::Collection<T>>, rows: Vec<Value>, cx: &mut App) {
            collection.update(cx, |collection, cx| {
                for row in rows {
                    let row: T = serde_json::from_value(row).unwrap();
                    collection.seed(sync::ShapeRow::key(&row), row);
                }
                cx.notify();
            });
        }
        let run = |id: &str, state: &str| json!({"id": id, "repository_id": "repo1", "number": 1, "name": "gate", "sha": "abc", "state": state, "created_at": "2026-12-01T00:00:00Z"});
        let jobs = |run: &str, n: usize, status: &str| -> Vec<Value> {
            (0..n).map(|j| json!({"id": format!("{run}-job{j}"), "run_id": run, "check": format!("check {j}"), "status": status})).collect()
        };
        assert_eq!(cx.update(ci_badge).count, 0, "no runs, no badge");
        cx.update(|cx| {
            let c = Store::global(cx).collections().clone();
            seed(&c.ci_runs, std::iter::once(run("live", "pending")).chain((0..200).map(|r| run(&format!("done{r}"), "success"))).collect(), cx);
            let mut rows = jobs("live", 3, "in_progress");
            rows.extend(jobs("live-q", 0, "queued"));
            rows.push(json!({"id": "live-queued", "run_id": "live", "check": "later", "status": "queued"}));
            // A finished run's stale in_progress job never counts.
            rows.extend((0..200).flat_map(|r| jobs(&format!("done{r}"), 20, "in_progress")));
            seed(&c.ci_jobs, rows, cx);
        });
        BADGE_DERIVES.with(|count| count.set(0));
        BADGE_JOBS.with(|count| count.set(0));
        let badge = cx.update(ci_badge);
        assert_eq!((badge.count, badge.tone), (3, domain::nav_badges::CountBadgeTone::Muted));
        for k in 0..5 {
            cx.update(|cx| {
                let runs = Store::global(cx).collections().ci_runs.clone();
                seed(&runs, vec![run(&format!("done{k}"), "failure")], cx);
            });
            for _ in 0..3 {
                assert_eq!(cx.update(ci_badge).count, 3);
            }
        }
        assert_eq!(BADGE_DERIVES.with(|count| count.get()), 6, "one derive per CI write");
        assert_eq!(BADGE_JOBS.with(|count| count.get()), 6 * 4, "only the pending run's jobs, never the other 4,000");
    }
}
