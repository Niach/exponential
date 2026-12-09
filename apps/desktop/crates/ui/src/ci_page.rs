//! #EXP-2172 — THE CI PAGE on the desktop, genUI catalog only (SAME LOOK
//! ×4): `fixtures/ci-page.json` (what), `fixtures/ci-page-view.json` (the
//! tree, node for node web's `apps/web/src/lib/ci-page-view.ts`), view `ci`,
//! [`crate::navigation::Screen::Ci`]: one root row after Devices across every
//! member team. The rules are `domain::ci_page`'s; this file lays the page
//! out ([`page_tree`]) and maps its events.
//!
//! DATA, all synced: `ci_runs` + `ci_jobs` (ours and GitHub Actions),
//! `pull_requests`, the sessions (a root's starter), the devices (the
//! runners), the repositories (name + default branch) and, #EXP-2214, the
//! merge queue's `merge_trains` + `merge_train_events`.

use std::rc::Rc;

use eui_gpui::host::ActionEvent;
use eui_gpui::view::SurfaceView;
use gpui::{
    App, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window,
};
use serde_json::{json, Value};
use sync::Store;

use domain::ci_page::{
    self as model, CiFilter, CiLiveRow, CiNeedsRow, CiPageInput, CiPageJob, CiPagePr, CiPageRepo, CiPageRun, CiPageRunner, CiPageSession,
    CiPageTrain, CiPageTrainEvent, CiPageUser, CiQueueNow, CiQueueRepo, CiQueueRow, CiRunFilter, CiRunKind, CiRunListRow, CiTab,
};
use domain::nav_badges::CountBadgeValue;

// ---------------------------------------------------------------------------
// The tree (ci-page-view.json)
// ---------------------------------------------------------------------------

/// The page's events (web `CI_PAGE_EVENTS`). Context keys: `run`, `job`,
/// `pr`, `device`, `url`; the pickers, tabs and menus carry their `value`.
pub(crate) const EVENT_TAB: &str = "ci-tab";
/// #EXP-2247: the Kind picker (`value` = all | pull_request | train |
/// release | branch).
pub(crate) const EVENT_KIND: &str = "ci-filter-kind";
pub(crate) const EVENT_STATUS: &str = "ci-filter-status";
pub(crate) const EVENT_REPOSITORY: &str = "ci-filter-repo";
pub(crate) const EVENT_OPEN_RUN: &str = "ci-open-run";
pub(crate) const EVENT_OPEN_JOB: &str = "ci-open-job";
pub(crate) const EVENT_OPEN_URL: &str = "ci-open-url";
pub(crate) const EVENT_OPEN_PR: &str = "ci-open-pr";
pub(crate) const EVENT_OPEN_RUNNER: &str = "ci-open-runner";
pub(crate) const EVENT_OPEN_RUNNERS: &str = "ci-open-runners";
/// The Up next ⋯ menu: `value` = merge-now | hold, context `pr`.
pub(crate) const EVENT_QUEUE_MENU: &str = "ci-queue-menu";
pub(crate) const EVENT_RESUME: &str = "ci-resume";

/// The page's own state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PageState {
    pub tab: CiTab,
    pub filter: CiRunFilter,
    /// #EXP-2247: the overview's Kind picker (None = all kinds).
    pub kind: Option<CiRunKind>,
    pub phone: bool,
}

fn vstack(id: &str, gap: &str, children: Vec<Value>) -> Value {
    json!({"id": id, "component": "Stack", "props": {"direction": "vertical", "gap": gap, "align": "stretch"}, "children": children})
}

fn hstack(id: &str, children: Vec<Value>) -> Value {
    json!({"id": id, "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "align": "center"}, "children": children})
}

/// One node, else an `hstack` of them (web's `trailing.length === 1 ? …`).
fn one_or_row(id: &str, mut nodes: Vec<Value>) -> Option<Value> {
    match nodes.len() {
        0 => None,
        1 => nodes.pop(),
        _ => Some(hstack(id, nodes)),
    }
}

fn relative(value: &str) -> Value {
    json!({"@call": "formatRelativeTime", "args": {"value": value}})
}

fn open_run(run: &str) -> Value {
    json!({"press": {"event": {"name": EVENT_OPEN_RUN, "context": {"run": run}}}})
}

fn open_pr(pr: &str) -> Value {
    json!({"press": {"event": {"name": EVENT_OPEN_PR, "context": {"pr": pr}}}})
}

fn glyph(id: &str, name: &str, tone: &str) -> Value {
    json!({"id": id, "component": "Icon", "props": {"name": name, "tone": tone, "size": "sm"}})
}

/// The filter bar (ci-page-view.json, #EXP-2169 "one look"): ONE Toolbar of
/// `Select{button}` pickers. #EXP-2247: Kind, status (Any status, Failed,
/// Mine: the live runs are Running now) and, wide, repository; wide adds the
/// runner Chip at its end.
fn filters(input: &CiPageInput, state: &PageState) -> Value {
    let id = model::test_id;
    let picker = |id: &str, label: &str, value: &str, options: Value, event: &str| {
        json!({
            "id": id,
            "component": "Select",
            "props": {"name": id, "label": label, "triggerVariant": "button", "value": value, "options": options},
            "on": {"change": {"event": {"name": event}}},
        })
    };
    let kinds: Vec<Value> = model::CI_KIND_FILTERS
        .iter()
        .map(|kind| json!({"label": model::kind_filter_label(*kind), "value": model::kind_filter_id(*kind)}))
        .collect();
    let kind = picker(id("kindFilter"), model::copy("filterLabels.kind"), model::kind_filter_id(state.kind), json!(kinds), EVENT_KIND);
    let statuses: Vec<Value> = [CiFilter::All, CiFilter::Failed, CiFilter::Mine]
        .iter()
        .map(|value| json!({"label": model::copy(&format!("filters.{}", value.id())), "value": value.id()}))
        .collect();
    let status = picker(id("statusFilter"), model::copy("filterLabels.status"), state.filter.status.id(), json!(statuses), EVENT_STATUS);
    let children = if state.phone {
        vec![kind, status]
    } else {
        let repository = picker(
            id("repoFilter"),
            model::copy("filterLabels.repository"),
            state.filter.repository_id.as_deref().unwrap_or("all"),
            json!(model::ci_repo_options(input)),
            EVENT_REPOSITORY,
        );
        vec![kind, status, repository]
    };
    let mut node = json!({"id": id("filters"), "component": "Toolbar", "children": children});
    if let Some((label, online)) = model::ci_runner_chip(input).filter(|_| !state.phone) {
        node["slots"] = json!({"trailing": {
            "id": id("runnerChip"),
            "component": "Chip",
            "props": {"label": label, "dot": if online { "$color.success" } else { "$color.mutedForeground" }, "pressable": true},
            "on": {"press": {"event": {"name": EVENT_OPEN_RUNNERS}}},
        }});
    }
    node
}

/// #EXP-2247: one finished run's row (web `runRow`): title, `#n · repo ·
/// kind · workflow` and, wide, `duration · age` trailing; phones fold the
/// duration into the subtitle and draw no trailing text.
fn run_row(row: &CiRunListRow, phone: bool) -> Value {
    let id = format!("{}.{}", model::test_id("runRow"), row.id);
    let leading = glyph(&format!("{id}.glyph"), row.glyph, row.tone);
    if phone {
        return json!({
            "id": id,
            "component": "Row",
            "props": {"title": row.title, "subtitle": row.phone_subtitle, "pressable": true},
            "slots": {"leading": leading},
            "on": open_run(&row.id),
        });
    }
    let age = relative(&row.at);
    let meta = match &row.duration {
        Some(duration) => json!({"@call": "fill", "args": {"template": "{duration} · {age}", "params": {"duration": duration, "age": age}}}),
        None => json!({"@call": "fill", "args": {"template": "{queued} · {age}", "params": {"queued": model::copy("waitingForRunner"), "age": age}}}),
    };
    json!({
        "id": id,
        "component": "Row",
        "props": {"title": row.title, "subtitle": row.subtitle, "pressable": true},
        "slots": {"leading": leading, "trailing": {"id": format!("{id}.meta"), "component": "Text", "props": {"text": meta, "variant": "muted"}}},
        "on": open_run(&row.id),
    })
}

/// The finished runs as day Sections, or the EmptyState.
fn run_sections(id: &str, input: &CiPageInput, filter: &CiRunFilter, kind: Option<CiRunKind>, phone: bool, empty: &str) -> Value {
    let kinds = kind.map(|kind| [kind]);
    let groups = model::ci_run_groups(input, filter, kinds.as_ref().map(|kinds| kinds.as_slice()));
    if groups.is_empty() {
        return json!({"id": id, "component": "EmptyState", "props": {"icon": "nav-ci", "title": empty, "size": "list"}});
    }
    let sections: Vec<Value> = groups
        .iter()
        .map(|group| {
            json!({
                "id": format!("{id}.{}", group.id),
                "component": "Section",
                "props": {"title": group.title, "count": group.rows.len()},
                "children": group.rows.iter().map(|row| run_row(row, phone)).collect::<Vec<_>>(),
            })
        })
        .collect();
    vstack(id, "md", sections)
}

fn filtered(state: &PageState) -> bool {
    state.filter.status != CiFilter::All || state.filter.repository_id.is_some() || state.kind.is_some()
}

/// A row's action button: Open log (our job, else the forge's page) or
/// Resume; phones draw Open log as its icon alone.
fn action_button(
    id: &str,
    action: Option<&str>,
    run_id: Option<&str>,
    job_id: Option<&str>,
    url: Option<&str>,
    pull_request_id: Option<&str>,
    phone: bool,
) -> Option<Value> {
    let copy = |key: &str| model::copy(&format!("queue.{key}"));
    match action {
        Some("open-log") => {
            let press = match job_id {
                Some(job) => json!({"event": {"name": EVENT_OPEN_JOB, "context": {"run": run_id, "job": job}}}),
                None => json!({"event": {"name": EVENT_OPEN_URL, "context": {"url": url}}}),
            };
            Some(json!({
                "id": format!("{id}.log"),
                "component": "Button",
                "props": {"label": copy("openLog"), "icon": "file-text", "variant": "outline", "size": if phone { "icon-xs" } else { "sm" }},
                "on": {"press": press},
            }))
        }
        Some("resume") => Some(json!({
            "id": format!("{id}.resume"),
            "component": "Button",
            "props": {"label": copy("resume"), "variant": "outline", "size": "sm"},
            "on": {"press": {"event": {"name": EVENT_RESUME, "context": {"pr": pull_request_id}}}},
        })),
        _ => None,
    }
}

// ── Overview ──────────────────────────────────────────────────────────────

/// A Needs you row: glyph, title, `#n · repo · what`, its one action; a
/// press opens the run, else the PR.
fn needs_row(row: &CiNeedsRow, phone: bool) -> Value {
    let id = format!("{}.{}", model::test_id("needsRow"), row.id);
    let action = action_button(
        &id,
        row.action,
        row.run_id.as_deref(),
        row.job_id.as_deref(),
        row.url.as_deref(),
        row.pull_request_id.as_deref(),
        phone,
    );
    let mut slots = json!({"leading": glyph(&format!("{id}.glyph"), row.glyph, row.tone)});
    if let Some(action) = action {
        slots["trailing"] = action;
    }
    json!({
        "id": id,
        "component": "Row",
        "props": {"title": row.title, "subtitle": if phone { &row.phone_subtitle } else { &row.subtitle }, "pressable": true},
        "slots": slots,
        "on": match &row.run_id {
            Some(run) => open_run(run),
            None => open_pr(row.pull_request_id.as_deref().unwrap_or_default()),
        },
    })
}

/// A Running now row: a merge queue batch (wide: its progress Ring and the
/// ETA) or a live run (wide: its duration).
fn live_row(row: &CiLiveRow, phone: bool) -> Value {
    let id = format!("{}.{}", model::test_id("liveRow"), row.id);
    let ring = row.progress.map(|progress| {
        json!({"id": format!("{id}.ring"), "component": "Ring", "props": {"value": progress as f64 / 100.0, "size": "sm", "tone": "info"}})
    });
    let text = json!({"id": format!("{id}.meta"), "component": "Text", "props": {"text": row.meta, "variant": "muted"}});
    let trailing = if phone {
        ring
    } else {
        Some(match ring {
            Some(ring) => hstack(&format!("{id}.trailing"), vec![ring, text]),
            None => text,
        })
    };
    let mut slots = json!({"leading": glyph(&format!("{id}.glyph"), row.glyph, row.tone)});
    if let Some(trailing) = trailing {
        slots["trailing"] = trailing;
    }
    let mut node = json!({
        "id": id,
        "component": "Row",
        "props": {"title": row.title, "subtitle": if phone { &row.phone_subtitle } else { &row.subtitle }, "pressable": true},
        "slots": slots,
    });
    if let Some(run) = &row.run_id {
        node["on"] = open_run(run);
    }
    node
}

/// The repository a Needs you row belongs to (its PR's, else its run's).
fn needs_repo<'a>(input: &'a CiPageInput, row: &CiNeedsRow) -> Option<&'a str> {
    match &row.pull_request_id {
        Some(pr) => input.pull_requests.iter().find(|p| &p.id == pr).map(|p| p.repository_id.as_str()),
        None => input.runs.iter().find(|run| row.run_id.as_deref() == Some(run.id.as_str())).map(|run| run.repository_id.as_str()),
    }
}

/// Needs you (danger tint) and Running now, each only when it has rows.
fn now_sections(input: &CiPageInput, repository_id: Option<&str>, phone: bool) -> Vec<Value> {
    let needs: Vec<CiNeedsRow> =
        model::ci_needs_you(input).into_iter().filter(|row| repository_id.is_none() || needs_repo(input, row) == repository_id).collect();
    let live = model::ci_running_now(input, repository_id);
    let mut out = Vec::new();
    if !needs.is_empty() {
        out.push(json!({
            "id": model::test_id("needs"),
            "component": "Section",
            "props": {"title": model::copy("needsYou"), "count": needs.len(), "tint": "danger"},
            "children": needs.iter().map(|row| needs_row(row, phone)).collect::<Vec<_>>(),
        }));
    }
    if !live.is_empty() {
        out.push(json!({
            "id": model::test_id("running"),
            "component": "Section",
            "props": {"title": model::copy("runningNow"), "count": live.len()},
            "children": live.iter().map(|row| live_row(row, phone)).collect::<Vec<_>>(),
        }));
    }
    out
}

/// THE OVERVIEW: Needs you, Running now, the filter bar, the finished runs
/// by day (the filters apply to these only).
fn overview_panel(input: &CiPageInput, state: &PageState) -> Value {
    let empty = if filtered(state) { model::copy("empty.filtered") } else { model::copy("empty.runs") };
    let mut children = now_sections(input, None, state.phone);
    children.push(filters(input, state));
    children.push(run_sections(model::test_id("runs"), input, &state.filter, state.kind, state.phone, empty));
    vstack(model::test_id("overview"), "lg", children)
}

// ── Merge queue ───────────────────────────────────────────────────────────

/// #EXP-2247: the batch testing now, ONE foldable Row (no Card): glyph,
/// title, `base @ sha …` (phones: the ETA, else the elapsed time), wide
/// trailing the progress Ring, the ETA (else elapsed) and Open run; its PRs
/// fold under it (compact rows, a press opens the PR).
fn now_row(now: &CiQueueNow, id: &str, phone: bool) -> Value {
    let (glyph_name, tone) = match now.status {
        "failed" => ("ci-failed", "danger"),
        "queued" => ("ci-queued", "neutral"),
        _ => ("ci-running", "info"),
    };
    let mut trailing: Vec<Value> = Vec::new();
    if let Some(progress) = now.progress {
        trailing.push(json!({"id": format!("{id}.ring"), "component": "Ring", "props": {"value": progress as f64 / 100.0, "size": "sm", "tone": "info"}}));
    }
    if !phone {
        trailing.push(json!({"id": format!("{id}.meta"), "component": "Text", "props": {"text": now.eta.as_ref().unwrap_or(&now.elapsed), "variant": "muted"}}));
        if let Some(run_id) = &now.run_id {
            trailing.push(json!({
                "id": format!("{id}.open"),
                "component": "Button",
                "props": {"label": model::copy("queue.openRun"), "icon": "external-link", "variant": "ghost", "size": "sm"},
                "on": open_run(run_id),
            }));
        }
    }
    let mut slots = json!({"leading": glyph(&format!("{id}.glyph"), glyph_name, tone)});
    if let Some(trailing) = one_or_row(&format!("{id}.trailing"), trailing) {
        slots["trailing"] = trailing;
    }
    let members: Vec<Value> = now
        .members
        .iter()
        .map(|m| {
            json!({
                "id": format!("{id}.member.{}", m.pull_request_id),
                "component": "Row",
                "props": {"title": m.title, "subtitle": m.identifier, "density": "compact", "pressable": true},
                "on": open_pr(&m.pull_request_id),
            })
        })
        .collect();
    let mut node = json!({
        "id": id,
        "component": "Row",
        "props": {"title": now.title, "subtitle": if phone { now.eta.as_ref().unwrap_or(&now.elapsed) } else { &now.subtitle }, "pressable": true, "open": false},
        "slots": slots,
        "children": members,
    });
    if let Some(run_id) = &now.run_id {
        node["on"] = open_run(run_id);
    }
    node
}

fn queue_row(row: &CiQueueRow, id: &str, phone: bool) -> Value {
    let copy = |key: &str| model::copy(&format!("queue.{key}"));
    let mut trailing: Vec<Value> = Vec::new();
    if let Some(at) = row.at.as_deref().filter(|_| !phone) {
        trailing.push(json!({"id": format!("{id}.at"), "component": "Text", "props": {"text": relative(at), "variant": "muted"}}));
    }
    if let Some(action) =
        action_button(id, row.action, row.run_id.as_deref(), row.job_id.as_deref(), row.url.as_deref(), Some(&row.pull_request_id), phone)
    {
        trailing.push(action);
    }
    if row.menu {
        trailing.push(json!({
            "id": format!("{id}.menu"),
            "component": "Menu",
            "props": {
                "label": copy("more"),
                "items": [
                    {"label": copy("menu.mergeNow"), "value": "merge-now"},
                    {"label": copy("menu.hold"), "value": "hold"},
                ],
            },
            "children": [{"id": format!("{id}.menu.button"), "component": "Button", "props": {"icon": "ellipsis", "variant": "ghost", "size": "icon-xs", "label": copy("more")}}],
            "on": {"select": {"event": {"name": EVENT_QUEUE_MENU, "context": {"pr": row.pull_request_id}}}},
        }));
    }
    let mut slots = json!({"leading": glyph(&format!("{id}.glyph"), row.glyph, row.tone)});
    if let Some(trailing) = one_or_row(&format!("{id}.trailing"), trailing) {
        slots["trailing"] = trailing;
    }
    json!({
        "id": id,
        "component": "Row",
        "props": {"title": row.title, "subtitle": row.subtitle, "pressable": true},
        "slots": slots,
        "on": open_pr(&row.pull_request_id),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fold {
    No,
    Open,
    Closed,
}

fn queue_section(id: &str, title: &str, rows: &[CiQueueRow], phone: bool, fold: Fold) -> Option<Value> {
    if rows.is_empty() {
        return None;
    }
    let mut props = json!({"title": title, "count": rows.len()});
    if fold != Fold::No {
        props["collapsible"] = json!(true);
        props["open"] = json!(fold == Fold::Open && rows.len() <= 5);
    }
    let row_id = model::test_id("queueRow");
    Some(json!({
        "id": id,
        "component": "Section",
        "props": props,
        "children": rows.iter().map(|row| queue_row(row, &format!("{row_id}.{}", row.id), phone)).collect::<Vec<_>>(),
    }))
}

/// One busy repository (web `queueRepo`): its Section (title = the
/// repository, the caption) over the batch testing now and Up next; then
/// Not ready yet (folded past 5), Sent back and Landed (folded). The repo
/// page draws no repository Section title.
fn queue_repo(repo: &CiQueueRepo, phone: bool, header: bool) -> Value {
    let copy = |key: &str| model::copy(&format!("queue.{key}"));
    let id = format!("{}.{}", model::test_id("queueRepo"), repo.repository_id);
    let now_id = model::test_id("queueNow");
    let row_id = model::test_id("queueRow");
    let head: Vec<Value> = repo
        .testing
        .iter()
        .map(|now| now_row(now, &format!("{now_id}.{}", now.train_id), phone))
        .chain(repo.up_next.iter().map(|row| queue_row(row, &format!("{row_id}.{}", row.id), phone)))
        .collect();
    let caption = if phone { &repo.phone_caption } else { &repo.caption };
    let mut children: Vec<Value> = Vec::new();
    if header || !head.is_empty() {
        // A header with nothing testing or up next is the band alone.
        let body = head;
        children.push(json!({
            "id": format!("{id}.head"),
            "component": "Section",
            "props": {"title": if header { repo.title.as_str() } else { copy("upNext") }, "caption": caption},
            "children": body,
        }));
    }
    children.extend(
        [
            queue_section(&format!("{id}.waiting"), copy("notReady"), &repo.waiting, phone, Fold::Open),
            queue_section(&format!("{id}.sent"), copy("sentBack"), &repo.sent_back, phone, Fold::No),
            queue_section(&format!("{id}.landed"), copy("landed"), &repo.landed, phone, Fold::Closed),
        ]
        .into_iter()
        .flatten(),
    );
    vstack(&id, "md", children)
}

/// The quiet repositories (nothing testing, up next, not ready or sent
/// back): ONE Section, a foldable Row each (`Nothing queued · n landed
/// today`), its Landed rows under it.
fn quiet_section(repos: &[&CiQueueRepo], phone: bool) -> Option<Value> {
    if repos.is_empty() {
        return None;
    }
    let quiet = model::test_id("queueQuiet");
    let children: Vec<Value> = repos
        .iter()
        .map(|repo| {
            let id = format!("{quiet}.{}", repo.repository_id);
            let mut node = json!({"id": id, "component": "Row", "props": {"title": repo.title, "subtitle": repo.quiet_caption}});
            if !repo.landed.is_empty() {
                node["props"]["open"] = json!(false);
                node["children"] = json!(repo.landed.iter().map(|row| queue_row(row, &format!("{id}.{}", row.id), phone)).collect::<Vec<_>>());
            }
            node
        })
        .collect();
    Some(json!({
        "id": quiet,
        "component": "Section",
        "props": {"title": model::copy("queue.quietTitle"), "count": repos.len()},
        "children": children,
    }))
}

/// #EXP-2580 (ci-page.json FLAKY CHECKS): the flake registry under the
/// queue, compact rows (check, repository, last seen, the count's Badge);
/// none = no Section.
fn flakes_section(input: &CiPageInput, repository_id: Option<&str>) -> Option<Value> {
    let rows = model::ci_flake_rows(input, repository_id);
    if rows.is_empty() {
        return None;
    }
    let row_id = model::test_id("flakeRow");
    let children: Vec<Value> = rows
        .iter()
        .map(|row| {
            let id = format!("{row_id}.{}", row.id);
            let mut props = json!({"title": row.title, "meta": relative(&row.last_seen_at), "density": "compact"});
            if let Some(repo) = &row.repo {
                props["subtitle"] = json!(repo);
            }
            json!({
                "id": id,
                "component": "Row",
                "props": props,
                "slots": {"trailing": {"id": format!("{id}.count"), "component": "Badge", "props": {"text": row.badge, "variant": "outline"}}},
            })
        })
        .collect();
    Some(json!({
        "id": model::test_id("queueFlakes"),
        "component": "Section",
        "props": {"title": model::copy("flakes.title"), "count": rows.len()},
        "children": children,
    }))
}

fn queue_panel(input: &CiPageInput, phone: bool, repository_id: Option<&str>) -> Value {
    let panel = queue_repos_panel(input, phone, repository_id);
    match flakes_section(input, repository_id) {
        Some(flakes) => vstack(&format!("{}.flaky", model::test_id("queue")), "xl", vec![panel, flakes]),
        None => panel,
    }
}

fn queue_repos_panel(input: &CiPageInput, phone: bool, repository_id: Option<&str>) -> Value {
    let id = model::test_id("queue");
    let repos: Vec<CiQueueRepo> =
        model::ci_queue(input).into_iter().filter(|repo| repository_id.is_none_or(|wanted| repo.repository_id == wanted)).collect();
    if repos.is_empty() {
        return json!({"id": id, "component": "EmptyState", "props": {"icon": "pr-batch", "title": model::copy("empty.train"), "size": "list"}});
    }
    if repository_id.is_some() {
        return vstack(id, "xl", repos.iter().map(|repo| queue_repo(repo, phone, false)).collect());
    }
    let quiet: Vec<&CiQueueRepo> = repos.iter().filter(|repo| repo.quiet).collect();
    let mut children: Vec<Value> = repos.iter().filter(|repo| !repo.quiet).map(|repo| queue_repo(repo, phone, true)).collect();
    children.extend(quiet_section(&quiet, phone));
    vstack(id, "xl", children)
}

// ── Runners ───────────────────────────────────────────────────────────────

fn runners_panel(input: &CiPageInput) -> Value {
    let id = model::test_id;
    let rows = model::ci_runner_rows(input);
    if rows.is_empty() {
        return json!({"id": id("runners"), "component": "EmptyState", "props": {"icon": "server", "title": model::copy("empty.runners"), "size": "list"}});
    }
    let row_id = id("runnerRow");
    let children: Vec<Value> = rows
        .iter()
        .map(|row| {
            let meta = match (&row.busy, &row.offline_since) {
                (Some(busy), _) => Some(json!(busy)),
                (None, Some(since)) => Some(json!({
                    "@call": "fill",
                    "args": {"template": model::copy("runners.offlineSince"), "params": {"time": relative(since)}},
                })),
                _ => None,
            };
            let mut props = json!({"icon": "server", "title": row.title, "subtitle": row.subtitle, "pressable": true});
            if let Some(meta) = meta {
                props["meta"] = meta;
            }
            let mut node = json!({
                "id": format!("{row_id}.{}", row.id),
                "component": "Row",
                "props": props,
                "on": {"press": {"event": {"name": EVENT_OPEN_RUNNER, "context": {"device": row.id}}}},
            });
            if let Some(queue) = &row.queue {
                node["slots"] = json!({"trailing": {"id": format!("{row_id}.{}.queue", row.id), "component": "Badge", "props": {"text": queue, "variant": "outline"}}});
            }
            node
        })
        .collect();
    json!({"id": id("runners"), "component": "Section", "props": {}, "children": children})
}

// ── The page ──────────────────────────────────────────────────────────────

/// The CI page's body (web's `ciPageTree`): the CURRENT tab's panel. The tab
/// switcher is the app's segmented capsule ([`crate::controls::page_tabs`],
/// #EXP-2169 "one look"), drawn by the view above this tree.
pub(crate) fn page_tree(input: &CiPageInput, state: &PageState) -> Value {
    match state.tab {
        CiTab::Overview => overview_panel(input, state),
        CiTab::Train => queue_panel(input, state.phone, None),
        CiTab::Runners => runners_panel(input),
    }
}

/// THE REPO PAGE'S RUNS TAB (#EXP-2247, web `ciRepoRunsTree`): a `Segmented`
/// of Overview · Merge queue (copy.tabs, phones copy.phoneTabs; `ci-tab`
/// carries the value), then that panel for ONE repository: its Needs you,
/// Running now and finished runs (no filter bar), or its merge queue (no
/// repository title). `tab` Runners reads as the overview.
pub(crate) fn repo_runs_tree(input: &CiPageInput, repository_id: &str, tab: CiTab, phone: bool) -> Value {
    let id = model::test_id;
    let tab = if tab == CiTab::Runners { CiTab::Overview } else { tab };
    let filter = CiRunFilter { status: CiFilter::All, repository_id: Some(repository_id.to_string()), source: None };
    let panel = match tab {
        CiTab::Train => queue_panel(input, phone, Some(repository_id)),
        _ => {
            let mut children = now_sections(input, Some(repository_id), phone);
            children.push(run_sections(&format!("{}.history", id("runs")), input, &filter, None, phone, model::copy("empty.runs")));
            vstack(id("overview"), "lg", children)
        }
    };
    let items: Vec<Value> = [CiTab::Overview, CiTab::Train].iter().map(|t| json!({"label": t.label(phone), "value": t.id()})).collect();
    vstack(
        id("runs"),
        "md",
        vec![
            json!({
                "id": id("tabs"),
                "component": "Segmented",
                "props": {"value": tab.id(), "size": "sm", "items": items},
                "on": {"change": {"event": {"name": EVENT_TAB}}},
            }),
            panel,
        ],
    )
}

/// The tab switcher's entries: copy.tabs, each counted (`ciTabCounts`,
/// zero = none).
fn page_tabs(input: Option<&CiPageInput>) -> Vec<crate::controls::PageTab> {
    let counts = input.map(model::ci_tab_counts).unwrap_or_default();
    model::CI_TABS
        .into_iter()
        .map(|tab| crate::controls::PageTab {
            value: tab.id().to_string(),
            label: tab.label(false).to_string(),
            count: Some(counts.of(tab)).filter(|count| *count > 0),
        })
        .collect()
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

/// #EXP-2580 (ci-page.json FLAKY CHECKS): the flake registry (`ci.flakes`,
/// not synced) per asked repository (None = every team's): read when a CI
/// tree first asks, and again every [`FLAKES_EVERY`] while one is drawn
/// (the fetch's end and its timer redraw the windows; a drawn tree asks
/// again, a stale read fetches).
#[derive(Default)]
struct CiFlakes {
    reads: std::collections::HashMap<Option<String>, FlakeRead>,
    revision: u64,
}

#[derive(Default)]
struct FlakeRead {
    rows: Vec<model::CiPageFlake>,
    at: Option<std::time::Instant>,
    inflight: bool,
}

impl gpui::Global for CiFlakes {}

const FLAKES_EVERY: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Reads `ci.flakes` for `repository_id` when never read or older than
/// [`FLAKES_EVERY`]; a failed read keeps the rows it had.
pub(crate) fn watch_flakes(repository_id: Option<&str>, cx: &mut App) {
    let key = repository_id.map(str::to_string);
    let due = cx
        .try_global::<CiFlakes>()
        .and_then(|flakes| flakes.reads.get(&key))
        .is_none_or(|read| !read.inflight && read.at.is_none_or(|at| at.elapsed() >= FLAKES_EVERY));
    if !due {
        return;
    }
    let Some(trpc) = crate::queries::trpc_client(cx) else { return };
    cx.default_global::<CiFlakes>().reads.entry(key.clone()).or_default().inflight = true;
    let read = cx.background_executor().spawn({
        let key = key.clone();
        async move { api::ci::flakes(&trpc, key.as_deref()) }
    });
    cx.spawn(async move |cx| {
        let result = read.await;
        let _ = cx.update(|cx| {
            let flakes = cx.default_global::<CiFlakes>();
            let read = flakes.reads.entry(key).or_default();
            read.inflight = false;
            read.at = Some(std::time::Instant::now());
            if let Ok(rows) = result {
                let rows: Vec<model::CiPageFlake> = rows
                    .into_iter()
                    .map(|row| model::CiPageFlake { repository_id: row.repository_id, name: row.name, flakes: row.flakes, last_seen_at: row.last_seen_at })
                    .collect();
                if read.rows != rows {
                    read.rows = rows;
                    flakes.revision += 1;
                }
            }
            cx.refresh_windows();
        });
        cx.background_executor().timer(FLAKES_EVERY).await;
        let _ = cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}

/// The last read of `repository_id`'s flake registry (empty before one).
pub(crate) fn flakes(repository_id: Option<&str>, cx: &App) -> Vec<model::CiPageFlake> {
    let key = repository_id.map(str::to_string);
    cx.try_global::<CiFlakes>().and_then(|flakes| flakes.reads.get(&key)).map(|read| read.rows.clone()).unwrap_or_default()
}

fn flakes_revision(cx: &App) -> u64 {
    cx.try_global::<CiFlakes>().map(|flakes| flakes.revision).unwrap_or_default()
}

/// Every synced row the page reads, as [`CiPageInput`] (`None` = no store).
pub(crate) fn live_input(cx: &App) -> Option<CiPageInput> {
    synced_input(page_repos(cx), None, cx)
}

/// [`live_input`] over the given `repos`; #EXP-2652: `only` = the runs and
/// jobs of that repository alone (its page shows no other's).
pub(crate) fn synced_input(repos: Vec<CiPageRepo>, only: Option<&str>, cx: &App) -> Option<CiPageInput> {
    let store = Store::try_global(cx)?;
    let collections = store.collections().clone();
    let viewer_id = crate::session_data::signed_in_user(cx).unwrap_or_default();
    let (runs, jobs): (Vec<CiPageRun>, Vec<CiPageJob>) = match only {
        None => (collections.ci_runs.read(cx).iter().map(page_run).collect(), collections.ci_jobs.read(cx).iter().map(page_job).collect()),
        Some(repository_id) => {
            let runs: Vec<CiPageRun> = collections.ci_runs.read(cx).iter().filter(|run| run.repository_id.as_deref() == Some(repository_id)).map(page_run).collect();
            let ids: std::collections::HashSet<&str> = runs.iter().map(|run| run.id.as_str()).collect();
            let jobs = collections.ci_jobs.read(cx).iter().filter(|job| ids.contains(job.run_id.as_str())).map(page_job).collect();
            (runs, jobs)
        }
    };
    let pull_requests: Vec<CiPagePr> = collections.pull_requests.read(cx).iter().map(page_pr).collect();
    let trains: Vec<CiPageTrain> = collections.merge_trains.read(cx).iter().map(page_train).collect();
    let train_events: Vec<CiPageTrainEvent> = collections.merge_train_events.read(cx).iter().map(page_train_event).collect();
    let sessions: Vec<CiPageSession> = collections
        .sessions
        .read(cx)
        .iter()
        .filter(|session| session.parent_id.is_none())
        .filter_map(|session| Some(CiPageSession { id: session.id.clone(), user_id: session.user_id.clone()? }))
        .collect();
    let runners: Vec<CiPageRunner> = collections
        .devices
        .read(cx)
        .iter()
        .filter(|device| device.runner.as_ref().is_some_and(|runner| runner["enabled"].as_bool() == Some(true)))
        .map(|device| {
            let settings = domain::ci_run::runner_settings(device.runner.as_ref());
            CiPageRunner {
                id: device.id.clone(),
                label: device.label.clone().unwrap_or_default(),
                platform: device.platform.clone(),
                labels: settings.labels,
                slots: settings.slots as i64,
                last_seen_at: device.last_seen_at.clone(),
            }
        })
        .collect();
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
    let utc_offset_minutes = i64::from(chrono::Local::now().offset().local_minus_utc() / 60);
    let flakes = flakes(None, cx);
    Some(CiPageInput { runs, jobs, repos, pull_requests, sessions, runners, users, trains, train_events, viewer_id, now, utc_offset_minutes, flakes })
}

/// The sidebar row's badge (nav-badges.json destination `ci`).
///
/// #EXP-2247: the CI page's Needs you rows (`ci_needs_you`).
/// #PERF-19: the rail derives it on every store change: it is memoised per
/// change of what it reads (the runs, their jobs, the PRs, the sessions,
/// the repositories' default branches, the merge queue's history) and folds
/// only the viewer's root sessions and the PRs of those (Needs you lists
/// only the viewer's PRs; release pipelines need no PR), never a whole CI
/// page's input.
#[cfg(test)]
thread_local! {
    /// #EXP-2658: the badge's derives and the jobs they read (the gate).
    static BADGE_DERIVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static BADGE_JOBS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn ci_badge(cx: &mut App) -> CountBadgeValue {
    type Key = (String, [gpui::EntityId; 6], [u64; 6]);
    thread_local! {
        static MEMO: std::cell::RefCell<Option<(Key, CountBadgeValue)>> = const { std::cell::RefCell::new(None) };
    }
    let Some(store) = Store::try_global(cx) else { return CountBadgeValue::default() };
    let c = store.collections();
    let viewer_id = crate::session_data::signed_in_user(cx).unwrap_or_default();
    let session_rows = c.sessions.read(cx);
    // The viewer's root sessions, not the sessions' revision: a session
    // write (every turn) moves none of them.
    let mut mine: Vec<&str> = session_rows
        .iter()
        .filter(|session| session.parent_id.is_none() && session.user_id.as_deref() == Some(viewer_id.as_str()))
        .map(|session| session.id.as_str())
        .collect();
    mine.sort_unstable();
    let roots = {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        mine.hash(&mut hasher);
        hasher.finish()
    };
    let key: Key = (
        viewer_id.clone(),
        [
            c.ci_runs.entity_id(),
            c.ci_jobs.entity_id(),
            c.pull_requests.entity_id(),
            c.sessions.entity_id(),
            c.repositories.entity_id(),
            c.merge_train_events.entity_id(),
        ],
        [
            c.ci_runs.read(cx).revision(),
            c.ci_jobs.read(cx).revision(),
            c.pull_requests.read(cx).revision(),
            roots,
            c.repositories.read(cx).revision(),
            c.merge_train_events.read(cx).revision(),
        ],
    );
    if let Some(badge) = MEMO.with(|memo| memo.borrow().as_ref().filter(|(at, _)| *at == key).map(|(_, badge)| *badge)) {
        return badge;
    }
    #[cfg(test)]
    BADGE_DERIVES.with(|count| count.set(count.get() + 1));
    let sessions: Vec<CiPageSession> = mine.iter().map(|id| CiPageSession { id: id.to_string(), user_id: viewer_id.clone() }).collect();
    let mine: std::collections::HashSet<&str> = mine.into_iter().collect();
    let pull_requests: Vec<CiPagePr> = c
        .pull_requests
        .read(cx)
        .iter()
        .filter(|pull| pull.root_session_id.as_deref().is_some_and(|root| mine.contains(root)))
        .map(page_pr)
        .collect();
    let pr_ids: std::collections::HashSet<&str> = pull_requests.iter().map(|pr| pr.id.as_str()).collect();
    let train_events: Vec<CiPageTrainEvent> =
        c.merge_train_events.read(cx).iter().filter(|event| pr_ids.contains(event.pull_request_id.as_str())).map(page_train_event).collect();
    let read_prs: std::collections::HashSet<&str> = pull_requests
        .iter()
        .filter(|pr| model::ci_needs_you_reads_pr(&pr.state, pr.merge_state.as_deref()))
        .map(|pr| pr.id.as_str())
        .collect();
    // #EXP-2658: only the runs Needs you reads (`ci_needs_you_runs`: the
    // viewer's PRs' runs, the newest release run per pipeline) and their
    // jobs (the run index), never every run and job of the account.
    let repos = page_repos(cx);
    let runs: Vec<CiPageRun> = c
        .ci_runs
        .read(cx)
        .iter()
        .filter(|run| match run.pull_request_id.as_deref() {
            Some(pr) => read_prs.contains(pr),
            None => {
                let parts = model::CiRunKindParts {
                    trigger: run.trigger.as_deref().unwrap_or_default(),
                    r#ref: run.r#ref.as_deref(),
                    pull_request_id: None,
                    merge_train_id: run.merge_train_id.as_deref(),
                    repository_id: run.repository_id.as_deref().unwrap_or_default(),
                };
                model::ci_run_kind_of(parts, &repos) == model::CiRunKind::Release
            }
        })
        .map(page_run)
        .collect();
    let mut input = CiPageInput {
        runs,
        jobs: Vec::new(),
        repos,
        pull_requests,
        sessions,
        runners: Vec::new(),
        users: Vec::new(),
        trains: Vec::new(),
        train_events,
        viewer_id,
        now: String::new(),
        utc_offset_minutes: 0,
        flakes: Vec::new(),
    };
    let read: std::collections::HashSet<String> = model::ci_needs_you_runs(&input).into_iter().map(str::to_string).collect();
    input.runs.retain(|run| read.contains(&run.id));
    let job_rows = c.ci_jobs.read(cx);
    let mut jobs: Vec<CiPageJob> = input.runs.iter().flat_map(|run| job_rows.in_group(&run.id)).map(page_job).collect();
    for id in input.train_events.iter().filter_map(|event| event.ci_job_id.as_deref()) {
        if !jobs.iter().any(|job| job.id == id) {
            if let Some(job) = job_rows.get(id) {
                jobs.push(page_job(job));
            }
        }
    }
    #[cfg(test)]
    BADGE_JOBS.with(|count| count.set(count.get() + jobs.len()));
    input.jobs = jobs;
    let badge = model::ci_badge(&input);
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
    state: PageState,
    view: Entity<SurfaceView>,
    last: Value,
    /// #EXP-2441: what the last tree was built from and its tabs. A render
    /// with the same inputs (a row's hover, the page's scroll, a frame the
    /// window asked for) reuses them: the build reads every run and job.
    built: Option<(TreeKey, bool, Vec<crate::controls::PageTab>)>,
    scroll: gpui::ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

/// #EXP-2441: everything [`page_tree`] reads: the page's state, each synced
/// table's revision, the viewer and the clock's second (a running row's
/// duration).
#[derive(Clone, PartialEq)]
struct TreeKey {
    state: PageState,
    revisions: Vec<u64>,
    viewer: String,
    second: i64,
}

/// #EXP-2441: the revision of every synced table [`synced_input`] reads, and
/// the flake registry's (empty = no store).
pub(crate) fn synced_revisions(cx: &App) -> Vec<u64> {
    let Some(store) = Store::try_global(cx) else { return Vec::new() };
    let c = store.collections();
    vec![
        c.ci_runs.read(cx).revision(),
        c.ci_jobs.read(cx).revision(),
        c.pull_requests.read(cx).revision(),
        c.merge_trains.read(cx).revision(),
        c.merge_train_events.read(cx).revision(),
        session_roots_stamp(cx),
        c.devices.read(cx).revision(),
        c.users.read(cx).revision(),
        c.repositories.read(cx).revision(),
        flakes_revision(cx),
    ]
}

fn tree_key(source: Source, state: &PageState, cx: &App) -> TreeKey {
    let revisions = if source == Source::Live { synced_revisions(cx) } else { Vec::new() };
    let viewer = if source == Source::Live { crate::session_data::signed_in_user(cx).unwrap_or_default() } else { String::new() };
    TreeKey { state: state.clone(), revisions, viewer, second: chrono::Utc::now().timestamp() }
}

/// #EXP-2555: what [`page_tree`] reads of the sessions (each root's id and
/// starter, [`page_input`]) as a stamp, re-hashed only when the sessions
/// move. The sessions' revision moves on every agent turn (a title, a
/// digest), and with it in [`TreeKey`] the next render (a hover) rebuilt the
/// whole page (a third of a second at ~42,000 jobs).
fn session_roots_stamp(cx: &App) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    thread_local! {
        static MEMO: std::cell::Cell<Option<(gpui::EntityId, u64, u64)>> = const { std::cell::Cell::new(None) };
    }
    let Some(store) = Store::try_global(cx) else { return 0 };
    let sessions = store.collections().sessions.clone();
    let (id, revision) = (sessions.entity_id(), sessions.read(cx).revision());
    if let Some((memo_id, memo_revision, stamp)) = MEMO.with(std::cell::Cell::get) {
        if memo_id == id && memo_revision == revision {
            return stamp;
        }
    }
    let mut roots: Vec<(&str, Option<&str>)> = sessions
        .read(cx)
        .iter()
        .filter(|session| session.parent_id.is_none())
        .map(|session| (session.id.as_str(), session.user_id.as_deref()))
        .collect();
    roots.sort_unstable();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    roots.hash(&mut hasher);
    let stamp = hasher.finish();
    MEMO.with(|memo| memo.set(Some((id, revision, stamp))));
    stamp
}

impl CiPageView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(Source::Live, window, cx)
    }

    /// ci-page.json `scenario`, no server, on the Overview.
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
                subscriptions.push(cx.observe(&collections.devices, |_, _, cx| cx.notify()));
                subscriptions.push(cx.observe(&collections.repositories, |_, _, cx| cx.notify()));
                subscriptions.push(cx.observe(&collections.merge_trains, |_, _, cx| cx.notify()));
                subscriptions.push(cx.observe(&collections.merge_train_events, |_, _, cx| cx.notify()));
            }
        }
        Self { source, state: PageState::default(), view, last: Value::Null, built: None, scroll: gpui::ScrollHandle::new(), _subscriptions: subscriptions }
    }

    fn on_action(&mut self, event: ActionEvent, cx: &mut Context<Self>) {
        match event.name.as_str() {
            // eUI Select fires `change {open}` on open/close: only a value moves it.
            EVENT_KIND => {
                if let Some(value) = event_value(&event) {
                    self.state.kind = model::CiRunKind::parse(&value);
                }
            }
            EVENT_STATUS => {
                if let Some(value) = event_value(&event) {
                    self.state.filter.status = CiFilter::parse(&value);
                }
            }
            EVENT_REPOSITORY => {
                if let Some(value) = event_value(&event) {
                    self.state.filter.repository_id = (value != "all").then_some(value);
                }
            }
            EVENT_OPEN_RUNNERS => self.state.tab = CiTab::Runners,
            EVENT_OPEN_RUNNER if self.source == Source::Live => {
                if let Some(device_id) = event.context["device"].as_str().map(str::to_string) {
                    crate::navigation::on_active_window(cx, move |window, cx| {
                        crate::navigation::navigate(window, cx, crate::navigation::Screen::Device { device_id });
                    });
                }
            }
            _ if self.source == Source::Live => {
                on_shared_action(&event, cx);
                return;
            }
            _ => return,
        }
        cx.notify();
    }

    /// The shots' tab (`ci_bench`).
    #[cfg(test)]
    pub(crate) fn set_tab(&mut self, tab: CiTab) {
        self.state.tab = tab;
    }

    fn input(&self, cx: &mut Context<Self>) -> Option<CiPageInput> {
        match self.source {
            // #EXP-2580: the specimen's Merge queue draws `specimenFlakes`.
            Source::Specimen => Some(CiPageInput { flakes: model::specimen_flakes(), ..model::scenario() }),
            Source::Live => live_input(cx),
        }
    }
}

/// A change's `value` (Select, Segmented, Menu).
pub(crate) fn event_value(event: &ActionEvent) -> Option<String> {
    event.payload.as_ref().and_then(|payload| payload["value"].as_str()).map(str::to_string)
}

/// The CI trees' shared events (the CI page and the repo page's Runs tab):
/// open a run (`?job=` our job), a URL, a pull request; the queue's Merge
/// now / Hold / Resume (`pullRequests.mergeNow` / `.hold`, a failure =
/// the toast). False = not one of them.
pub(crate) fn on_shared_action(event: &ActionEvent, cx: &mut App) -> bool {
    let context = |key: &str| event.context[key].as_str().map(str::to_string);
    match event.name.as_str() {
        EVENT_OPEN_RUN => {
            let run = context("run").or_else(|| event.payload.as_ref().and_then(|payload| payload["id"].as_str()).map(str::to_string));
            if let Some(run_id) = run {
                crate::navigation::on_active_window(cx, move |window, cx| {
                    crate::navigation::navigate(window, cx, crate::navigation::Screen::CiRun { run_id, job: None });
                });
            }
        }
        EVENT_OPEN_JOB => {
            if let (Some(run_id), Some(job)) = (context("run"), context("job")) {
                crate::navigation::on_active_window(cx, move |window, cx| {
                    crate::navigation::navigate(window, cx, crate::navigation::Screen::CiRun { run_id, job: Some(job) });
                });
            }
        }
        EVENT_OPEN_URL => {
            if let Some(url) = context("url") {
                cx.open_url(&url);
            }
        }
        EVENT_OPEN_PR => {
            if let Some(pr_id) = context("pr") {
                open_pull_request(&pr_id, cx);
            }
        }
        EVENT_QUEUE_MENU => {
            let Some(pr) = context("pr") else { return true };
            match event_value(event).as_deref() {
                Some("merge-now") => crate::pr_merge::run_train_op(pr, crate::pr_merge::TrainOp::MergeNow, cx),
                Some("hold") => crate::pr_merge::run_train_op(pr, crate::pr_merge::TrainOp::Hold(true), cx),
                _ => {}
            }
        }
        EVENT_RESUME => {
            if let Some(pr) = context("pr") {
                crate::pr_merge::run_train_op(pr, crate::pr_merge::TrainOp::Hold(false), cx);
            }
        }
        _ => return false,
    }
    true
}

/// A queue row's press: the PR's chat (its root session), else its page on
/// the forge.
pub(crate) fn open_pull_request(pr_id: &str, cx: &mut App) {
    let Some(store) = Store::try_global(cx) else { return };
    let Some(pr) = store.collections().pull_requests.read(cx).get(pr_id).cloned() else { return };
    match pr.root_session_id.clone().or(pr.session_id.clone()) {
        Some(session_id) => crate::navigation::on_active_window(cx, move |window, cx| {
            crate::navigation::navigate(window, cx, crate::navigation::Screen::Chat { session_id });
        }),
        None => {
            if let Some(url) = pr.url.as_deref() {
                cx.open_url(url);
            }
        }
    }
}

impl Render for CiPageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "CiPageView").entered();
        if self.source == Source::Live {
            watch_flakes(None, cx);
        }
        let key = tree_key(self.source, &self.state, cx);
        if self.built.as_ref().is_none_or(|(built, _, _)| *built != key) {
            let _span = tracing::trace_span!("ci_page.build").entered();
            let input = self.input(cx);
            let tree = input
                .as_ref()
                .map(|input| page_tree(input, &self.state))
                .unwrap_or_else(|| json!({"id": model::test_id("page"), "component": "Skeleton", "props": {"rows": 6}}));
            crate::ci_run::show(&self.view, &mut self.last, tree, cx);
            self.built = Some((key, input.is_some(), page_tabs(input.as_ref())));
        }
        let (has_input, page_tabs) = self.built.as_ref().map(|(_, has, tabs)| (*has, tabs.clone())).unwrap_or_default();
        if has_input {
            crate::tab_probe::content("ci", window);
        }
        let weak = cx.entity().downgrade();
        let on_pick: Rc<dyn Fn(String, &mut Window, &mut App)> = Rc::new(move |value, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                if let Some(tab) = CiTab::parse(&value) {
                    this.state.tab = tab;
                    cx.notify();
                }
            });
        });
        let tabs = crate::controls::page_tabs(model::test_id("tabs"), page_tabs, self.state.tab.id(), on_pick, cx);
        // #EXP-2169 ("one look"): the device page's column and entity heading
        // (`nav-ci` + "CI").
        let heading = crate::scroll_pane::page_heading(gpui_component::Icon::new(crate::icons::registry::NAV_CI), model::copy("title").into(), cx);
        // Web: the heading, then (space-y-4) the switcher over the panel.
        let body = gpui_component::v_flex().gap_4().child(tabs).child(self.view.clone());
        let column = gpui_component::v_flex().gap_6().child(crate::controls::web_rem(heading)).child(body);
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
            input.runners.clear();
            input.trains.clear();
            input.train_events.clear();
        }
        // #EXP-2247: nothing live in the merge queue: the finished trains,
        // the open PRs without a queue state, the landed events only.
        if name == "quiet" {
            input.trains.retain(|train| train.finished_at.is_some());
            for pr in input.pull_requests.iter_mut().filter(|pr| pr.state == "open") {
                pr.merge_state = None;
                pr.merge_wait = None;
                pr.merge_hold = None;
            }
            input.train_events.retain(|event| event.kind == "landed");
        }
        input
    }

    /// #EXP-2172 / #EXP-2247: ci-page-view.json — the CI page node for node
    /// as web builds it (the three tabs, the repo page's Runs tab).
    #[test]
    fn the_ci_page_replays_ci_page_view() {
        let fixture: Value = serde_json::from_str(VIEW_FIXTURE).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        assert!(cases.iter().any(|case| case["repositoryId"].is_string()), "the repo page's Runs tab cases");
        for case in cases {
            let world = world(case["world"].as_str().unwrap());
            let phone = case["phone"].as_bool() == Some(true);
            // #EXP-2169: a `repositoryId` case = the repo page's Runs tab
            // (#EXP-2247: its inner tab, the overview first).
            if let Some(repository_id) = case["repositoryId"].as_str() {
                let tab = case["tab"].as_str().and_then(CiTab::parse).unwrap_or_default();
                let got = normalized(&repo_runs_tree(&world, repository_id, tab, phone));
                if let Some(drift) = first_drift("", &got, &normalized(&case["tree"])) {
                    panic!("{}: {drift}", case["name"]);
                }
                continue;
            }
            let state = PageState {
                tab: CiTab::parse(case["tab"].as_str().unwrap()).unwrap(),
                filter: serde_json::from_value(case["filter"].clone()).unwrap(),
                kind: case["kind"].as_str().and_then(model::CiRunKind::parse),
                phone,
            };
            let got = normalized(&page_tree(&world, &state));
            if let Some(drift) = first_drift("", &got, &normalized(&case["tree"])) {
                panic!("{}: {drift}", case["name"]);
            }
        }
    }

    /// #EXP-2580: ci-page-view.json `flakeCases`: the same worlds plus the
    /// flake registry (the Merge queue's Flaky checks Section).
    #[test]
    fn the_flaky_checks_replay_ci_page_view() {
        let fixture: Value = serde_json::from_str(VIEW_FIXTURE).unwrap();
        let cases = fixture["flakeCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let mut world = world(case["world"].as_str().unwrap());
            world.flakes = serde_json::from_value(case["flakes"].clone()).unwrap();
            let phone = case["phone"].as_bool() == Some(true);
            let got = if let Some(repository_id) = case["repositoryId"].as_str() {
                let tab = case["tab"].as_str().and_then(CiTab::parse).unwrap_or_default();
                repo_runs_tree(&world, repository_id, tab, phone)
            } else {
                let state = PageState {
                    tab: CiTab::parse(case["tab"].as_str().unwrap()).unwrap(),
                    filter: serde_json::from_value(case["filter"].clone()).unwrap(),
                    kind: case["kind"].as_str().and_then(model::CiRunKind::parse),
                    phone,
                };
                page_tree(&world, &state)
            };
            if let Some(drift) = first_drift("", &normalized(&got), &normalized(&case["tree"])) {
                panic!("{}: {drift}", case["name"]);
            }
        }
    }

    #[test]
    fn every_fixture_tree_mounts() {
        let fixture: Value = serde_json::from_str(VIEW_FIXTURE).unwrap();
        for case in fixture["cases"].as_array().unwrap().iter().chain(fixture["flakeCases"].as_array().unwrap()) {
            let nested: eui_core::NestedNode = serde_json::from_value(case["tree"].clone()).expect("a nested node");
            let mut surface = eui_core::surface::Surface::new("ci", Default::default());
            let outcome = surface.set_nested(nested);
            let errors: Vec<_> = outcome.issues.iter().filter(|issue| format!("{issue:?}").contains("nknown")).collect();
            assert!(errors.is_empty(), "{errors:?}");
        }
    }

    /// #EXP-2441: a render with nothing new (a row's hover, the page's
    /// scroll, a frame another view asked for) reuses the built tree; a
    /// synced change builds it again. The build read every run and job (a
    /// third of a second at ~42,000 jobs) on every hover.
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

    /// #EXP-2555: a session write that moves no root and no starter (an
    /// agent turn: its title, its digest) builds nothing; a new root does.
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
        let write = |vcx: &mut gpui::VisualTestContext, row: domain::rows::SessionRow| {
            vcx.update(|_, cx| {
                let sessions = Store::global(cx).collections().sessions.clone();
                sessions.update(cx, |sessions, cx| {
                    sessions.seed(sync::ShapeRow::key(&row), row);
                    cx.notify();
                });
            });
        };
        let (view, vcx) = cx.add_window_view(|window, cx| CiPageView::new(window, cx));
        write(vcx, session("s1", "First"));
        vcx.run_until_parked();
        let builds = || spans.entries("ci_page.build");
        let settled = builds();
        for k in 0..3 {
            write(vcx, session("s1", &format!("Turn {k}")));
            view.update(vcx, |_, cx| cx.notify());
            vcx.run_until_parked();
        }
        // The clock's second may tick once meanwhile (a running row's duration).
        assert!(builds() <= settled + 1, "agent turns built the tree {} times", builds() - settled);
        let turned = builds();
        write(vcx, session("s2", "A new root"));
        view.update(vcx, |_, cx| cx.notify());
        vcx.run_until_parked();
        assert!(builds() > turned, "a new root builds the tree again");
    }

    /// #EXP-2658: the sidebar's CI badge derives once per CI write, and
    /// reads only the jobs of the runs Needs you reads (the viewer's PRs'
    /// runs, the newest release per pipeline), never every job; its count
    /// is the whole input's.
    #[gpui::test]
    fn the_badge_reads_only_its_runs_jobs(cx: &mut gpui::TestAppContext) {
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
        let run = |id: &str, pr: &str, state: &str, at: usize| {
            json!({"id": id, "repository_id": "repo1", "number": at, "name": "test", "sha": "abc", "trigger": "pull_request", "pull_request_id": pr, "state": state, "created_at": format!("2026-12-01T00:{:02}:{:02}Z", at / 60 % 60, at % 60)})
        };
        let jobs = |run: &str, n: usize, conclusion: &str| -> Vec<Value> {
            (0..n).map(|j| json!({"id": format!("{run}-job{j}"), "run_id": run, "check": format!("check {j}"), "status": "completed", "conclusion": if j == 0 { conclusion } else { "success" }})).collect()
        };
        cx.update(|cx| {
            let viewer = crate::session_data::signed_in_user(cx).unwrap_or_default();
            let c = Store::global(cx).collections().clone();
            seed(&c.sessions, vec![json!({"id": "s1", "team_id": "t0", "root_id": "s1", "user_id": viewer, "status": "idle", "created_at": "2026-12-01T00:00:00Z", "updated_at": "2026-12-01T00:00:00Z"})], cx);
            seed(
                &c.pull_requests,
                vec![
                    json!({"id": "pr1", "repository_id": "repo1", "number": 1, "state": "open", "title": "Mine", "root_session_id": "s1"}),
                    json!({"id": "pr2", "repository_id": "repo1", "number": 2, "state": "open", "title": "Theirs"}),
                ],
                cx,
            );
            seed(&c.ci_runs, std::iter::once(run("mine", "pr1", "failed", 0)).chain((0..200).map(|r| run(&format!("other{r}"), "pr2", "failed", r + 1))).collect(), cx);
            seed(&c.ci_jobs, jobs("mine", 3, "failure").into_iter().chain((0..200).flat_map(|r| jobs(&format!("other{r}"), 20, "failure"))).collect(), cx);
        });
        let whole = cx.update(|cx| synced_input(page_repos(cx), None, cx).map(|input| model::ci_badge(&input)).unwrap());
        BADGE_DERIVES.with(|count| count.set(0));
        BADGE_JOBS.with(|count| count.set(0));
        assert_eq!(cx.update(ci_badge), whole);
        assert_eq!(whole.count, 1, "the viewer's failing PR");
        for k in 0..10 {
            cx.update(|cx| {
                let runs = Store::global(cx).collections().ci_runs.clone();
                seed(&runs, vec![run(&format!("other{k}"), "pr2", if k % 2 == 0 { "passed" } else { "running" }, k + 1)], cx);
            });
            // Every frame asks; one derive per write.
            for _ in 0..3 {
                assert_eq!(cx.update(ci_badge), whole);
            }
        }
        assert_eq!(BADGE_DERIVES.with(|count| count.get()), 11, "one derive per CI write");
        assert_eq!(BADGE_JOBS.with(|count| count.get()), 11 * 3, "only the viewer's run's jobs, never the other 4,000");
    }

}
