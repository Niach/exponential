//! #EXP-1617 / #EXP-1804 — our own CI on the desktop, genUI catalog only
//! (SAME LOOK ×4): THE CI RUN PAGE (`fixtures/ci-run.json`, view `ci-run`,
//! [`CiRunView`]; [`crate::navigation::Screen::CiRun`], the in-app target of
//! every check's `details_url` `/t/<team>/ci/<runId>?job=<jobId>`) and a
//! device's CI RUNNER SECTION (`fixtures/runner-settings.json`, view
//! `machine-settings`, [`RunnerSection`] in the device settings dialog).
//! Both are documents of catalog components painted by the SDK's gpui
//! painter; the rules are `domain::ci_run`'s.
//!
//! DATA: the synced `ci_runs` / `ci_jobs` rows and the devices shape; the
//! selected job's log through tRPC `ci.log` (read once from 0, then from
//! `nextOffset` every `liveTailMs` while not `complete`); #EXP-2724: a
//! finished run's jobs also through `ci.runJobs` once (the ci-jobs shape
//! keeps only the last 24–30 h), shown with the synced ones. WRITES: `ci.rerun`
//! (then the new run opens), `ci.cancel`, `ci.setRunner` (the device owner).

use std::rc::Rc;
use std::time::Duration;

use eui_gpui::host::{ActionEvent, HostPlugin};
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{
    div, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Task, WeakEntity, Window,
};
use serde_json::{json, Value};
use sync::Store;

use domain::ci_run::{self as model, RunnerSettings};
use domain::rows::{CiJobRow, CiRunRow, DeviceRow};

use crate::queries;

// ---------------------------------------------------------------------------
// The document host
// ---------------------------------------------------------------------------

/// The painter's host for these documents: the IDE's icons, every action to
/// `on_action` (deferred: the surface is mid-update when it fires).
pub(crate) struct ActionHost {
    pub(crate) on_action: Rc<dyn Fn(ActionEvent, &mut App)>,
}

impl HostPlugin for ActionHost {
    fn icon(&self, name: &str) -> Option<SharedString> {
        crate::exponential_ui_host::icon_path(name)
    }

    fn on_action(&self, event: &ActionEvent, cx: &mut App) {
        let (on_action, event) = (self.on_action.clone(), event.clone());
        cx.defer(move |cx| on_action(event, cx));
    }
}

/// A document of catalog components in the Exponential theme (dark, the
/// frame's width), its actions routed to `on_action`.
pub(crate) fn mount(surface_id: &str, on_action: Rc<dyn Fn(ActionEvent, &mut App)>, window: &mut Window, cx: &mut App) -> Entity<SurfaceView> {
    mount_host(surface_id, Rc::new(ActionHost { on_action }), window, cx)
}

/// [`mount`] with the document's own host plugin.
pub(crate) fn mount_host(surface_id: &str, host: Rc<dyn HostPlugin>, window: &mut Window, cx: &mut App) -> Entity<SurfaceView> {
    // #EXP-2549: the runner and Models sections draw inside the Settings
    // dialog's layer: their popups paint above it.
    mount_layered(surface_id, host, crate::settings::dialog::LAYER_PRIORITY, window, cx)
}

/// #EXP-2443: [`mount_host`] whose Menus and Popovers paint from
/// `layer_priority` up (a document inside a host popup, the floating
/// Assistant's Dock sheet: [`crate::dock::SHEET_PRIORITY`]).
pub(crate) fn mount_layered(surface_id: &str, host: Rc<dyn HostPlugin>, layer_priority: usize, window: &mut Window, cx: &mut App) -> Entity<SurfaceView> {
    let options = SurfaceViewOptions {
        layer_priority,
        surface_id: surface_id.to_string(),
        theme: eui_core::themes::builtin_theme(crate::exponential_ui_host::THEME_ID),
        mode: theme::mode(),
        host,
        width: None,
        settings: Some(eui_core::surface::SurfaceSettings {
            mode: crate::exponential_ui_host::mode_setting(),
            reduced_motion: theme::motion::reduce_motion(),
            ..Default::default()
        }),
        ..Default::default()
    };
    cx.new(|cx| {
        let mut view = SurfaceView::new(options, window, cx);
        // #EXP-2549: the Settings search draws these sections filtered.
        view.set_filterable(true);
        view
    })
}

/// Shows `tree` (a nested catalog node) on `view` when it changed.
pub(crate) fn show(view: &Entity<SurfaceView>, last: &mut Value, tree: Value, cx: &mut App) {
    if *last == tree {
        return;
    }
    let nested: eui_core::NestedNode = match serde_json::from_value(tree.clone()) {
        Ok(nested) => nested,
        Err(error) => {
            log::warn!("[ci] the document does not parse: {error}");
            return;
        }
    };
    *last = tree;
    view.update(cx, |view, cx| {
        let outcome = view.set_nested(nested, cx);
        if !outcome.issues.is_empty() {
            log::debug!("[ci] document issues: {:?}", outcome.issues);
        }
    });
}

pub(crate) fn set_data(view: &Entity<SurfaceView>, path: &str, value: Value, cx: &mut App) {
    view.update(cx, |view, cx| {
        if let Err(error) = view.set_data(path, Some(value), cx) {
            log::warn!("[ci] the document data {path}: {error}");
        }
    });
}

/// #EDE-359: a section's document, drawn by its own view or (headless)
/// embedded in a page's one document ([`crate::device_settings`]): the
/// tree and data as last shown, and where its actions go.
pub(crate) struct Part {
    view: Option<Entity<SurfaceView>>,
    tree: Value,
    data: serde_json::Map<String, Value>,
    on_action: Rc<dyn Fn(ActionEvent, &mut App)>,
}

impl Part {
    /// Drawn by its own view ([`mount`]).
    pub(crate) fn mounted(surface_id: &str, on_action: Rc<dyn Fn(ActionEvent, &mut App)>, window: &mut Window, cx: &mut App) -> Self {
        let view = mount(surface_id, on_action.clone(), window, cx);
        Self { view: Some(view), tree: Value::Null, data: Default::default(), on_action }
    }

    /// Kept for a page's document.
    pub(crate) fn headless(on_action: Rc<dyn Fn(ActionEvent, &mut App)>) -> Self {
        Self { view: None, tree: Value::Null, data: Default::default(), on_action }
    }

    pub(crate) fn show(&mut self, tree: Value, cx: &mut App) {
        match &self.view {
            Some(view) => show(view, &mut self.tree, tree, cx),
            None => self.tree = tree,
        }
    }

    /// `path` = `/<key>`.
    pub(crate) fn set_data(&mut self, path: &str, value: Value, cx: &mut App) {
        self.data.insert(path.trim_start_matches('/').to_string(), value.clone());
        if let Some(view) = &self.view {
            set_data(view, path, value, cx);
        }
    }

    pub(crate) fn view(&self) -> Option<Entity<SurfaceView>> {
        self.view.clone()
    }

    pub(crate) fn tree(&self) -> &Value {
        &self.tree
    }

    pub(crate) fn data(&self) -> &serde_json::Map<String, Value> {
        &self.data
    }

    /// Where its document's actions go (a page routes them here; cloned
    /// so the section is free to update itself).
    pub(crate) fn actor(&self) -> Rc<dyn Fn(ActionEvent, &mut App)> {
        self.on_action.clone()
    }
}

// ---------------------------------------------------------------------------
// The run page
// ---------------------------------------------------------------------------

/// The page's events (web `CI_RUN_EVENTS`).
pub(crate) const EVENT_SELECT: &str = "ci-select-job";
pub(crate) const EVENT_RERUN: &str = "ci-rerun";
pub(crate) const EVENT_CANCEL: &str = "ci-cancel";
pub(crate) const EVENT_RERUN_ALL: &str = "ci-rerun-all";
pub(crate) const EVENT_OPEN_EXTERNAL: &str = "ci-open-external";
pub(crate) const EVENT_MENU: &str = "ci-run-menu";
/// #EXP-2439: the jobs filter field's text changed (payload `value`).
pub(crate) const EVENT_FILTER: &str = "ci-filter-jobs";
/// #EXP-2665: a JobGraph node was picked (payload `id`).
pub(crate) const EVENT_GRAPH: &str = "ci-graph-select";
/// #EXP-2997: show the diagnostic's log line (context `job`, `line`).
pub(crate) const EVENT_GO_TO_LINE: &str = "ci-go-to-line";

/// The run page's input (ci-run-view.json `ciRun`).
pub(crate) struct PageInput<'a> {
    pub run: &'a CiRunRow,
    pub jobs: &'a [CiJobRow],
    /// The SELECTED job (`None` = `defaultJob`).
    pub selected: Option<&'a str>,
    /// The selected job's log as read so far (`None` = not read).
    pub log: Option<&'a str>,
    pub now_ms: i64,
    pub phone: bool,
    /// The button in flight: `rerun` | `rerunAll` | `cancel`.
    pub busy: Option<&'a str>,
    /// #EXP-2172: the repository's full name (`None` while not synced).
    pub repository: Option<&'a str>,
    /// The run's pull request (number, base), when known.
    pub pull_request: Option<(i64, &'a str)>,
    /// The author's name, when known.
    pub author: Option<&'a str>,
    /// #EXP-2994: its pull request goes first (`by` = who chose it); an owner
    /// `may_first` change that.
    pub first: Option<&'a domain::pr_checks::ChecksFirst>,
    pub may_first: bool,
    /// Phones: drilled into the selected job (the tree is its Card alone).
    pub job_open: bool,
    /// #EXP-2439: the jobs filter field's text (empty = every job).
    pub filter: &'a str,
    /// #EXP-2997: the selected job's log line asked for (`ci_line_anchor`).
    pub anchor: Option<&'a str>,
    /// #EXP-2214 (ci-page.json `ciRunContext`): its kind (a Badge first in
    /// the chips), a merge queue run's batch title and What happened.
    pub context: Option<&'a domain::ci_page::CiRunContext>,
    pub runner_label: &'a dyn Fn(&CiJobRow) -> Option<String>,
}

/// `ciRunTitle`: the run's title, else (#EXP-2214) a merge queue run's
/// batch, else the pipeline's name.
pub(crate) fn run_title_of(run: &CiRunRow, context: Option<&domain::ci_page::CiRunContext>) -> String {
    run.title
        .clone()
        .filter(|title| !title.is_empty())
        .or_else(|| context.and_then(|context| context.title.clone()))
        .unwrap_or_else(|| run.name.clone())
}

/// One job (web `jobCard`, #EXP-2665): its head over ONE `LogView` whose
/// folding sections are the steps (`ciLogSections`), or the muted
/// copy.emptyLog for a finished job without a log.
fn job_card(input: &PageInput, job: &CiJobRow, log: Option<&str>) -> Value {
    let id = model::test_id;
    let text = log.unwrap_or_default();
    let running = job.status != "completed";
    let log_id = format!("{}.{}", id("log"), job.id);
    let log_node = if text.is_empty() && job.status != "in_progress" {
        json!({"id": log_id, "component": "Text", "props": {"text": model::copy("emptyLog"), "variant": "muted"}})
    } else {
        let max_lines = model::CI_RUN["logMaxLines"][if input.phone { "phone" } else { "wide" }].clone();
        let steps = model::ci_steps_of(job.steps.as_ref());
        let mut node = json!({
            "id": log_id,
            "component": "LogView",
            "props": {
                "lines": model::ci_log_lines(text),
                "sections": model::ci_log_sections(text, &steps, running, input.now_ms),
                "follow": running,
                "maxLines": max_lines,
            },
        });
        if let Some(anchor) = input.anchor {
            node["props"]["selection"] = json!(anchor);
        }
        node
    };
    let children = vec![log_node];
    let runner = (input.runner_label)(job);
    // #EXP-2439: no card around the job: its head over the log.
    let card = format!("{}.{}", id("jobCard"), job.id);
    let head = json!({
        "id": format!("{card}.head"),
        "component": "Stack",
        "props": {"direction": "vertical", "gap": "xs", "align": "stretch"},
        "children": [
            {"id": format!("{card}.title"), "component": "Text", "props": {"text": job.check, "variant": "title"}},
            {"id": format!("{card}.summary"), "component": "Text", "props": {"text": model::ci_job_summary(job, runner.as_deref(), input.now_ms), "variant": "muted"}},
        ],
    });
    let mut all = vec![head];
    all.extend(children);
    json!({"id": card, "component": "Stack", "props": {"direction": "vertical", "gap": "md", "align": "stretch"}, "children": all})
}

/// #EXP-2997 (web `failureNode`): the diagnostic (where, which test, what it
/// says) over Go to line; the plain Alert when the log names none.
fn failure_node(failure: &model::CiFailureSummary, job: &str) -> Value {
    let id = model::test_id("failure");
    let Some(line) = failure.line else {
        return json!({"id": id, "component": "Alert", "props": {"type": "error", "title": failure.title, "message": failure.message}});
    };
    let text = |part: &str, text: &str, variant: &str| json!({"id": format!("{id}.{part}"), "component": "Text", "props": {"text": text, "variant": variant}});
    let mut children = vec![json!({
        "id": format!("{id}.head"),
        "component": "Stack",
        "props": {"direction": "horizontal", "gap": "sm", "align": "center"},
        "children": [
            {"id": format!("{id}.glyph"), "component": "Icon", "props": {"name": domain::ci_page::status_tone(model::CiRunStatus::Failed).0, "tone": "danger", "size": "sm"}},
            {"id": format!("{id}.title"), "component": "Text", "props": {"text": failure.title, "variant": "label", "tone": "danger"}},
        ],
    })];
    children.extend(failure.file.as_deref().map(|file| text("file", file, "code")));
    children.extend(failure.test.as_deref().map(|test| text("test", test, "label")));
    let mut message = text("message", &failure.message, "code");
    message["props"]["lines"] = json!(model::failure_lines());
    children.push(message);
    let mut foot = vec![json!({
        "id": model::test_id("goToLine"),
        "component": "Button",
        "props": {"label": model::copy("failure.goToLine").replace("{line}", &line.to_string()), "icon": "arrow-down", "variant": "outline", "size": "sm"},
        "on": {"press": {"event": {"name": EVENT_GO_TO_LINE, "context": {"job": job, "line": line}}}},
    })];
    foot.extend(failure.exit_code.as_deref().map(|code| text("exit", &model::copy("failure.exitCode").replace("{code}", code), "muted")));
    children.push(json!({
        "id": format!("{id}.foot"),
        "component": "Stack",
        "props": {"direction": "horizontal", "gap": "sm", "align": "center", "justify": "between"},
        "children": foot,
    }));
    json!({
        "id": id,
        "component": "Card",
        "children": [{"id": format!("{id}.lines"), "component": "Stack", "props": {"direction": "vertical", "gap": "sm", "align": "stretch"}, "children": children}],
    })
}

/// #EXP-2439: where the jobs filter field keeps its text (renderer data).
pub(crate) const JOB_FILTER_PATH: &str = "/jobFilter";
/// #EXP-2439: the wide job list's own scroll height.
const JOBS_MAX_HEIGHT: u32 = 560;

/// #EXP-2439: a job row shows while the filter's text (trimmed, any case)
/// is in its title; an empty filter keeps every row.
pub(crate) fn job_matches(title: &str, filter: &str) -> bool {
    let query = filter.trim().to_lowercase();
    query.is_empty() || title.to_lowercase().contains(&query)
}

fn page(children: Vec<Value>) -> Value {
    json!({"id": model::test_id("page"), "component": "Stack", "props": {"direction": "vertical", "gap": "lg", "align": "stretch"}, "children": children})
}

/// The run page as ONE document (ci-run.json LAYOUT; node for node web's
/// `ciRunTree`, ci-run-view.json).
pub(crate) fn page_tree(input: &PageInput) -> Value {
    let id = model::test_id;
    let run = input.run;
    let selected: Option<String> = input.selected.map(str::to_string).or_else(|| model::ci_default_job(input.jobs, None));
    let job_of = |job_id: &str| input.jobs.iter().find(|job| job.id == job_id);
    if input.phone && input.job_open {
        if let Some(job) = selected.as_deref().and_then(job_of) {
            return page(vec![job_card(input, job, input.log)]);
        }
    }
    let number = run.number.unwrap_or_default();
    let mut head = Vec::new();
    head.push(json!({"id": "ci-run-heading", "component": "Heading", "props": {"text": run_title_of(run, input.context), "level": if input.phone { "h3" } else { "h2" }}}));
    if !input.phone {
        let at = run.started_at.as_deref().or(run.created_at.as_deref()).map(crate::ci_page::iso_instant).unwrap_or_default();
        let age = json!({"@call": "formatRelativeTime", "args": {"value": at}});
        head.push(json!({
            "id": "ci-run-name",
            "component": "Text",
            "props": {
                "text": {"@call": "fill", "args": {
                    "template": "{workflow} · {repository}{age}",
                    "params": {
                        "workflow": format!("{} #{number}", run.name),
                        "repository": input.repository.unwrap_or_default(),
                        "age": {"@call": "fill", "args": {"template": " · {t}", "params": {"t": age}}},
                    },
                }},
                "variant": "muted",
            },
        }));
    }
    let kind = input
        .context
        .map(|context| json!({"id": format!("{}.kind", id("chips")), "component": "Badge", "props": {"text": context.badge, "variant": "outline"}}));
    let chips: Vec<Value> = kind
        .into_iter()
        .chain(model::ci_run_chips(run, input.jobs, input.runner_label, input.pull_request, input.author, input.first, input.now_ms).iter().map(|chip| {
            let mut props = json!({"label": chip.label});
            if let Some(icon) = chip.icon {
                props["icon"] = json!(icon);
            }
            if let Some(dot) = chip.dot {
                props["dot"] = json!(dot);
            }
            json!({"id": format!("{}.{}", id("chips"), chip.id), "component": "Chip", "props": props})
        }))
        .collect();
    let chips = json!({"id": id("chips"), "component": "Stack", "props": {"direction": "horizontal", "gap": "xs", "align": "center", "wrap": true}, "children": chips});
    let actions = model::ci_run_actions(run, input.may_first.then_some(input.first.is_some()));
    let busy = input.busy.is_some();
    let button = |key: &str, label: &str, event: &str, busy_key: Option<&str>, extra: Value| -> Value {
        let mut props = json!({"label": label, "size": "sm"});
        if let Value::Object(extra) = extra {
            props.as_object_mut().unwrap().extend(extra);
        }
        if let Some(busy_key) = busy_key {
            props["loading"] = json!(input.busy == Some(busy_key));
        }
        props["disabled"] = json!(busy);
        json!({"id": id(key), "component": "Button", "props": props, "on": {"press": {"event": {"name": event}}}})
    };
    let mut buttons = Vec::new();
    match actions.primary {
        Some(model::CiPrimary::Cancel) => buttons.push(button("cancel", model::copy("cancel"), EVENT_CANCEL, Some("cancel"), json!({"icon": "circle-stop"}))),
        Some(model::CiPrimary::RerunFailed) => buttons.push(button("rerun", model::copy("rerunFailed"), EVENT_RERUN, Some("rerun"), json!({"icon": "refresh-cw"}))),
        Some(model::CiPrimary::RerunAll) => buttons.push(button("rerunAll", model::copy("rerunAll"), EVENT_RERUN_ALL, Some("rerunAll"), json!({"icon": "refresh-cw"}))),
        None => {}
    }
    // #EXP-2665 (Danny: "Remove it"): no Fix with an agent; nothing on CI
    // asks the viewer to act.
    if !actions.menu.is_empty() {
        let items: Vec<Value> = actions
            .menu
            .iter()
            .map(|item| json!({"label": model::copy(item), "value": item}))
            .collect();
        buttons.push(json!({
            "id": id("more"),
            "component": "Menu",
            "props": {"label": model::copy("more"), "align": "end", "items": items},
            "on": {"select": {"event": {"name": EVENT_MENU}}},
            "children": [{"id": format!("{}.button", id("more")), "component": "Button", "props": {"icon": "ellipsis", "variant": "ghost", "size": "icon", "label": model::copy("more"), "disabled": busy}}],
        }));
    }
    let has_buttons = !buttons.is_empty();
    let actions_node = json!({"id": "ci-run-actions", "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "align": "center"}, "children": buttons});
    let bar = if input.phone {
        let mut children = vec![chips];
        if has_buttons {
            children.push(actions_node);
        }
        json!({"id": "ci-run-bar", "component": "Stack", "props": {"direction": "vertical", "gap": "sm", "align": "stretch"}, "children": children})
    } else {
        let mut node = json!({"id": "ci-run-bar", "component": "Toolbar", "children": [chips]});
        if has_buttons {
            node["slots"] = json!({"trailing": actions_node});
        }
        node
    };
    let mut children = vec![
        json!({"id": "ci-run-title", "component": "Stack", "props": {"direction": "vertical", "gap": "xs", "align": "stretch"}, "children": head}),
        bar,
    ];
    // #EXP-2214: a merge queue run's What happened, one row per PR.
    let outcome = input.context.map(|context| context.outcome.as_slice()).unwrap_or_default();
    if !outcome.is_empty() {
        let mut props = json!({"title": domain::ci_page::copy("queue.whatHappened")});
        if let Some(caption) = input.context.and_then(|context| context.caption.as_deref()) {
            props["caption"] = json!(caption);
        }
        let rows: Vec<Value> = outcome
            .iter()
            .map(|row| {
                let row_id = format!("ci-run-outcome.{}", row.pull_request_id);
                let mut slots = json!({"leading": {"id": format!("{row_id}.glyph"), "component": "Icon", "props": {"name": row.glyph, "tone": row.tone, "size": "sm"}}});
                if let Some(job) = &row.job_id {
                    slots["trailing"] = json!({
                        "id": format!("{row_id}.log"),
                        "component": "Button",
                        "props": {"label": domain::ci_page::copy("queue.openLog"), "icon": "file-text", "variant": "outline", "size": "sm"},
                        "on": {"press": {"event": {"name": EVENT_SELECT, "context": {"job": job}}}},
                    });
                }
                json!({
                    "id": row_id,
                    "component": "Row",
                    "props": {"identifier": row.identifier, "title": row.title, "subtitle": row.text, "pressable": true},
                    "slots": slots,
                    "on": {"press": {"event": {"name": crate::ci_page::EVENT_OPEN_PR, "context": {"pr": row.pull_request_id}}}},
                })
            })
            .collect();
        children.push(json!({"id": "ci-run-outcome", "component": "Section", "props": props, "children": rows}));
    }
    if let Some(error) = run.error.as_ref().filter(|error| !error.is_empty()) {
        children.push(json!({"id": "ci-run-error", "component": "Alert", "props": {"type": "error", "title": model::copy("pipelineError"), "message": error}}));
        return page(children);
    }
    let failed = selected
        .as_deref()
        .and_then(job_of)
        .filter(|job| model::ci_job_status(&job.status, job.conclusion.as_deref()) == model::CiRunStatus::Failed);
    if let Some((job, failure)) = failed.and_then(|job| Some((job, model::ci_failure_summary(Some(&job.check), input.log)?))) {
        children.push(failure_node(&failure, &job.id));
    }
    if input.jobs.is_empty() {
        return page(children);
    }
    let rows = model::ci_job_rows(input.jobs, input.now_ms);
    // #EXP-2439: only a list that can overflow gets the filter field (a
    // filter over a few jobs is noise); a hidden field filters nothing.
    let filterable = rows.len() > model::job_filter_above();
    let pairs: Vec<(&str, Option<&str>)> = input.jobs.iter().map(|job| (job.status.as_str(), job.conclusion.as_deref())).collect();
    let job_rows: Vec<Value> = rows
        .iter()
        .filter(|row| !filterable || job_matches(&row.title, input.filter))
        .map(|row| {
            let row_id = format!("{}.{}", id("jobRow"), row.id);
            let mut props = json!({"title": row.title, "selected": selected.as_deref() == Some(row.id.as_str()), "pressable": true});
            if let (Some(subtitle), false) = (&row.subtitle, input.phone) {
                props["subtitle"] = json!(subtitle);
            }
            if let Some(duration) = &row.duration {
                props["meta"] = json!(duration);
            } else if let (Some(subtitle), true) = (&row.subtitle, input.phone) {
                props["meta"] = json!(subtitle);
            }
            if input.phone {
                props["chevron"] = json!("right");
            }
            json!({
                "id": row_id,
                "component": "Row",
                "props": props,
                "slots": {"leading": {"id": format!("{row_id}.glyph"), "component": "Icon", "props": {"name": row.glyph.concept(), "tone": row.status_tone.id(), "size": "sm"}}},
                "on": {"press": {"event": {"name": EVENT_SELECT, "context": {"job": row.id}}}},
            })
        })
        .collect();
    // #EXP-2439: the list's head (its counts wrap in full), a filter field
    // the renderer applies by itself and, wide, a scroll of its own.
    let jobs_head = json!({
        "id": "ci-run-jobs-head",
        "component": "Stack",
        "props": {"direction": "vertical", "gap": "xs", "align": "stretch"},
        "children": [
            {"id": "ci-run-jobs-title", "component": "Text", "props": {"text": model::copy("jobs"), "variant": "label"}},
            {"id": "ci-run-jobs-caption", "component": "Text", "props": {"text": model::ci_jobs_caption(&pairs), "variant": "caption"}},
        ],
    });
    let filter = json!({
        "id": "ci-run-jobs-filter",
        "component": "Input",
        "props": {"label": model::copy("filterJobs"), "name": "jobFilter", "type": "search", "placeholder": model::copy("filterJobs"), "variant": "box", "size": "sm", "value": {"@path": JOB_FILTER_PATH}},
        "on": {"change": {"event": {"name": EVENT_FILTER}}},
    });
    // Nothing matches: a muted line instead of the rows.
    let section = if job_rows.is_empty() {
        json!({"id": "ci-run-jobs-none", "component": "Text", "props": {"text": model::copy("noJobMatches"), "variant": "muted"}})
    } else {
        json!({"id": "ci-run-jobs-section", "component": "Section", "children": job_rows})
    };
    if input.phone {
        children.push(json!({"id": "ci-run-jobs-list", "component": "Stack", "props": {"direction": "vertical", "gap": "sm", "align": "stretch"}, "children": if filterable { vec![jobs_head, filter, section] } else { vec![jobs_head, section] }}));
    } else {
        // #EXP-2665: the jobs as GitHub's graph (stages by `needs`) over the
        // list and the selected job; a node picks the job.
        if input.jobs.len() > 1 {
            let mut props = json!({"jobs": model::ci_job_graph(input.jobs, input.now_ms)});
            if let Some(selected) = &selected {
                props["value"] = json!(selected);
            }
            children.push(json!({"id": "ci-run-graph", "component": "JobGraph", "props": props, "on": {"select": {"event": {"name": EVENT_GRAPH}}}}));
        }
        let scroll = json!({"id": "ci-run-jobs-scroll", "component": "ScrollArea", "props": {"maxHeight": JOBS_MAX_HEIGHT}, "children": [section]});
        let mut grid = vec![json!({"id": "ci-run-jobs-list", "component": "Box", "style": {"flexDirection": "column", "gap": "$spacing.sm"}, "children": if filterable { vec![jobs_head, filter, scroll] } else { vec![jobs_head, scroll] }})];
        if let Some(job) = selected.as_deref().and_then(job_of) {
            grid.push(json!({"id": "ci-run-detail", "component": "Box", "style": {"minWidth": 0, "flexDirection": "column"}, "children": [job_card(input, job, input.log)]}));
        }
        children.push(json!({
            "id": "ci-run-jobs",
            "component": "Box",
            "style": {"display": "grid", "gridTemplateColumns": "300px minmax(0, 1fr)", "gap": "$spacing.lg", "alignItems": "start"},
            "children": grid,
        }));
    }
    page(children)
}

/// The specimen's data: ci-run.json `specimen`; DEV-ONLY
/// `EXP_DEV_CI_RUN_SOURCE=train` (#EXP-2214) = ci-run-view.json's merge
/// queue run (the batch title, What happened, Open log), for its picture.
fn specimen_model() -> &'static Value {
    fn view_case(pick: fn(&Value) -> bool) -> Value {
        let view: Value = serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/ci-run-view.json")).unwrap_or_default();
        // #EXP-2665: the detail cases (their jobs carry key + needs).
        let Some(case) = view["detailCases"].as_array().and_then(|cases| cases.iter().find(|case| pick(case) && case["phone"] != true)) else {
            return Value::Null;
        };
        let mut model = case["model"].clone();
        for key in ["selected", "log", "now"] {
            model[key] = case[key].clone();
        }
        model
    }
    static TRAIN: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| view_case(|case| case["model"]["context"]["kind"] == "train"));
    match std::env::var("EXP_DEV_CI_RUN_SOURCE").as_deref() {
        Ok("train") if TRAIN.is_object() => &TRAIN,
        _ => &model::CI_RUN["specimen"],
    }
}

/// #EXP-2214 (ci-page.json `ciRunContext`): the run's kind and, a merge
/// queue run, its train, the train's history and the repository's PRs.
fn run_context(run: &CiRunRow, jobs: &[CiJobRow], cx: &App) -> domain::ci_page::CiRunContext {
    let page_run = crate::ci_page::page_run(run);
    let mut input = domain::ci_page::CiPageInput {
        repos: crate::ci_page::page_repos(cx),
        jobs: jobs.iter().map(crate::ci_page::page_job).collect(),
        ..Default::default()
    };
    if let Some(store) = Store::try_global(cx) {
        let collections = store.collections();
        let train_id = run.merge_train_id.as_deref();
        input.pull_requests = collections
            .pull_requests
            .read(cx)
            .iter()
            .filter(|pr| Some(pr.id.as_str()) == run.pull_request_id.as_deref() || (train_id.is_some() && pr.repository_id == run.repository_id))
            .map(crate::ci_page::page_pr)
            .collect();
        if let Some(train_id) = train_id {
            input.trains = collections.merge_trains.read(cx).get(train_id).map(crate::ci_page::page_train).into_iter().collect();
            input.train_events = collections
                .merge_train_events
                .read(cx)
                .iter()
                .filter(|event| event.merge_train_id.as_deref() == Some(train_id))
                .map(crate::ci_page::page_train_event)
                .collect();
        }
    }
    domain::ci_page::ci_run_context(&page_run, &input)
}

/// Where the page's data comes from.
#[derive(Clone, PartialEq)]
enum Source {

    /// The synced run `run_id`.
    Live(String),
    /// ci-run.json `specimen` (the shot).
    Specimen,
}

/// A job's log as read so far.
#[derive(Clone, Default)]
struct LogState {
    text: String,
    next_offset: u64,
    complete: bool,
}

/// THE run page.
pub(crate) struct CiRunView {
    source: Source,
    /// The job asked for (`?job=`, then a row press).
    requested: Option<String>,
    logs: std::collections::HashMap<String, LogState>,
    /// The tail of the log being read (`None` = none).
    tail: Option<(String, Task<()>)>,
    /// The button in flight (`rerun` | `cancel`).
    busy: Option<&'static str>,
    /// #EXP-2439: the jobs filter field's text.
    filter: String,
    /// #EXP-2997: the log line asked for, of one job.
    asked: Option<(String, String)>,
    /// #EXP-2724: a finished run's jobs read on demand (the run they are of).
    read_jobs: Option<(String, Vec<CiJobRow>)>,
    /// The `ci.runJobs` read in flight (the run it reads).
    reading: Option<(String, Task<()>)>,
    view: Entity<SurfaceView>,
    last: Value,
    scroll: gpui::ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl CiRunView {
    /// The live page of run `run_id`, `job` selected when it is one of its.
    pub(crate) fn new(run_id: String, job: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(Source::Live(run_id), job, window, cx)
    }

    /// ci-run.json `specimen`, no server.
    pub(crate) fn specimen(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self::build(Source::Specimen, None, window, cx);
        let specimen = specimen_model();
        let log = specimen["log"].as_str().unwrap_or_default().to_string();
        let selected = specimen["selected"].as_str().unwrap_or_default().to_string();
        this.logs.insert(selected, LogState { next_offset: log.len() as u64, text: log, complete: true });
        this
    }

    fn build(source: Source, requested: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        let on_action: Rc<dyn Fn(ActionEvent, &mut App)> = Rc::new(move |event, cx| {
            let _ = weak.update(cx, |this, cx| this.on_action(event, cx));
        });
        let view = mount(&format!("ci-run-{}", cx.entity_id()), on_action, window, cx);
        let mut subscriptions = Vec::new();
        if source != Source::Specimen {
            if let Some(store) = Store::try_global(cx) {
                let collections = store.collections().clone();
                subscriptions.push(cx.observe(&collections.ci_runs, |_, _, cx| cx.notify()));
                subscriptions.push(cx.observe(&collections.ci_jobs, |_, _, cx| cx.notify()));
                subscriptions.push(cx.observe(&collections.pull_requests, |_, _, cx| cx.notify()));
                subscriptions.push(cx.observe(&collections.devices, |_, _, cx| cx.notify()));
                subscriptions.push(cx.observe(&collections.merge_trains, |_, _, cx| cx.notify()));
                subscriptions.push(cx.observe(&collections.merge_train_events, |_, _, cx| cx.notify()));
            }
        }
        Self {
            source,
            requested,
            logs: Default::default(),
            tail: None,
            busy: None,
            filter: String::new(),
            asked: None,
            read_jobs: None,
            reading: None,
            view,
            last: Value::Null,
            scroll: gpui::ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    #[cfg(test)]
    pub(crate) fn surface(&self) -> Entity<SurfaceView> {
        self.view.clone()
    }

    /// Whether this view shows `run_id` with `job` asked for.
    pub(crate) fn shows(&self, run_id: &str, job: Option<&str>) -> bool {
        self.source == Source::Live(run_id.to_string()) && self.requested.as_deref() == job
    }

    fn on_action(&mut self, event: ActionEvent, cx: &mut Context<Self>) {
        match event.name.as_str() {
            EVENT_GO_TO_LINE => {
                if let (Some(job), Some(line)) = (event.context["job"].as_str(), event.context["line"].as_f64()) {
                    let anchor = model::ci_line_anchor(line as i64, self.anchor_of(Some(job)));
                    self.asked = Some((job.to_string(), anchor));
                    cx.notify();
                }
            }
            EVENT_SELECT => {
                // A phone fold closing selects nothing new.
                if event.context["open"].as_bool() != Some(false) {
                    self.requested = event.context["job"].as_str().map(str::to_string);
                    cx.notify();
                }
            }
            EVENT_GRAPH => {
                if let Some(job) = event.payload.as_ref().and_then(|payload| payload["id"].as_str().or_else(|| payload["value"].as_str())) {
                    self.requested = Some(job.to_string());
                    cx.notify();
                }
            }
            EVENT_FILTER => {
                let text = event.payload.as_ref().and_then(|payload| payload["value"].as_str()).unwrap_or_default().to_string();
                if text != self.filter {
                    self.filter = text;
                    cx.notify();
                }
            }
            EVENT_RERUN if self.busy.is_none() => self.rerun(true, cx),
            EVENT_RERUN_ALL if self.busy.is_none() => self.rerun(false, cx),
            EVENT_CANCEL if self.busy.is_none() => self.cancel(cx),
            EVENT_MENU => match event.payload.as_ref().and_then(|payload| payload["value"].as_str()) {
                Some("rerunAll") if self.busy.is_none() => self.rerun(false, cx),
                // #EXP-2994: its pull request goes first, or stops that.
                Some(value @ ("runFirst" | "stopFirst")) => {
                    if let Some(id) = self.live_run(cx).and_then(|run| run.pull_request_id) {
                        crate::pr_merge::run_train_op(id, crate::pr_merge::TrainOp::First(value == "runFirst"), cx);
                    }
                }
                Some("openExternal") => {
                    if let Some(url) = self.live_run(cx).and_then(|run| run.external_url).filter(|url| !url.is_empty()) {
                        cx.open_url(&url);
                    }
                }
                _ => {}
            },
            EVENT_OPEN_EXTERNAL => {
                if let Some(url) = self.live_run(cx).and_then(|run| run.external_url).filter(|url| !url.is_empty()) {
                    cx.open_url(&url);
                }
            }
            // #EXP-2214: a What happened row opens its pull request on the forge.
            crate::ci_page::EVENT_OPEN_PR if self.source != Source::Specimen => {
                let pr = event.context["pr"].as_str().unwrap_or_default();
                let url = Store::try_global(cx).and_then(|store| store.collections().pull_requests.read(cx).get(pr).and_then(|pr| pr.url.clone()));
                if let Some(url) = url.filter(|url| !url.is_empty()) {
                    cx.open_url(&url);
                }
            }
            _ => {}
        }
    }

    /// #EXP-2997: the log line asked for of the job `selected`.
    fn anchor_of(&self, selected: Option<&str>) -> Option<&str> {
        self.asked.as_ref().filter(|(job, _)| Some(job.as_str()) == selected).map(|(_, anchor)| anchor.as_str())
    }

    fn run_id(&self) -> Option<String> {
        match &self.source {
            Source::Live(run_id) => Some(run_id.clone()),
            Source::Specimen => None,
        }
    }

    /// The synced run this page shows (`None` = the specimen, or not synced).
    fn live_run(&self, cx: &App) -> Option<CiRunRow> {
        let run_id = self.run_id()?;
        Store::try_global(cx)?.collections().ci_runs.read(cx).get(&run_id).cloned()
    }

    fn rerun(&mut self, failed_only: bool, cx: &mut Context<Self>) {
        let (Some(run_id), Some(trpc)) = (self.run_id(), queries::trpc_client(cx)) else { return };
        self.busy = Some(if failed_only { "rerun" } else { "rerunAll" });
        cx.notify();
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let result = cx.background_executor().spawn(async move { api::ci::rerun(&trpc, &run_id, failed_only) }).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                cx.notify();
            });
            let _ = cx.update(|cx| match result {
                Ok(run_id) => crate::navigation::on_active_window(cx, move |window, cx| {
                    crate::navigation::navigate(window, cx, crate::navigation::Screen::CiRun { run_id, job: None });
                }),
                Err(err) => crate::action_error::failed_action_err("re-run", "the run", &err, cx),
            });
        })
        .detach();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        let (Some(run_id), Some(trpc)) = (self.run_id(), queries::trpc_client(cx)) else { return };
        self.busy = Some("cancel");
        cx.notify();
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let result = cx.background_executor().spawn(async move { api::ci::cancel(&trpc, &run_id) }).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                cx.notify();
            });
            if let Err(err) = result {
                let _ = cx.update(|cx| crate::action_error::failed_action_err("cancel", "the run", &err, cx));
            }
        })
        .detach();
    }

    /// Reads `job_id`'s log from where it stopped and keeps reading every
    /// `liveTailMs` while it is not complete; one tail at a time (selecting
    /// another job drops this one).
    fn tail_log(&mut self, job_id: &str, cx: &mut Context<Self>) {
        if self.tail.as_ref().is_some_and(|(id, _)| id == job_id) || self.logs.get(job_id).is_some_and(|log| log.complete) {
            return;
        }
        if queries::trpc_client(cx).is_none() {
            return;
        }
        let job_id = job_id.to_string();
        let id = job_id.clone();
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx| loop {
            let Ok((offset, Some(trpc))) =
                this.update(cx, |this, cx| (this.logs.get(&job_id).map(|log| log.next_offset).unwrap_or(0), queries::trpc_client(cx)))
            else {
                return;
            };
            let read_id = job_id.clone();
            let read = cx.background_executor().spawn(async move { api::ci::log(&trpc, &read_id, offset) }).await;
            let done = this.update(cx, |this, cx| {
                let done = match read {
                    Ok(read) => {
                        let log = this.logs.entry(job_id.clone()).or_default();
                        if read.next_offset >= log.next_offset {
                            log.text.push_str(&read.text);
                            log.next_offset = read.next_offset;
                        }
                        log.complete = read.complete;
                        read.complete
                    }
                    Err(err) => {
                        log::warn!("[ci] ci.log {job_id}: {err}");
                        true
                    }
                };
                if done {
                    this.tail = None;
                }
                cx.notify();
                done
            });
            if !matches!(done, Ok(false)) {
                return;
            }
            cx.background_executor().timer(Duration::from_millis(model::live_tail_ms())).await;
        });
        self.tail = Some((id, task));
    }

    /// #EXP-2724: reads a FINISHED run's jobs once (`ci.runJobs`); a pending
    /// run's open jobs are all synced.
    fn read_jobs(&mut self, run_id: &str, cx: &mut Context<Self>) {
        if self.read_jobs.as_ref().is_some_and(|(id, _)| id == run_id) || self.reading.as_ref().is_some_and(|(id, _)| id == run_id) {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else { return };
        let id = run_id.to_string();
        let task = cx.spawn({
            let id = id.clone();
            async move |this: WeakEntity<Self>, cx| {
                let read_id = id.clone();
                let read = cx.background_executor().spawn(async move { api::ci::run_jobs(&trpc, &read_id) }).await;
                let _ = this.update(cx, |this, cx| {
                    match read {
                        Ok(jobs) => this.read_jobs = Some((id.clone(), jobs)),
                        Err(err) => {
                            log::warn!("[ci] ci.runJobs {id}: {err}");
                            this.read_jobs = Some((id.clone(), Vec::new()));
                        }
                    }
                    this.reading = None;
                    cx.notify();
                });
            }
        });
        self.reading = Some((id, task));
    }

    fn page(&mut self, cx: &mut Context<Self>) -> Option<Value> {
        match self.source.clone() {
            Source::Specimen => {
                let specimen = specimen_model();
                let now = specimen["now"].as_str().and_then(domain::instant::parse_instant).unwrap_or_default();
                let run = model::fixture_run(&specimen["run"]);
                let jobs = model::fixture_jobs(&specimen["jobs"]);
                let selected = model::ci_default_job(&jobs, self.requested.as_deref());
                let log = selected.as_ref().and_then(|id| self.logs.get(id)).map(|log| log.text.clone());
                let context: Option<domain::ci_page::CiRunContext> = serde_json::from_value(specimen["context"].clone()).ok();
                Some(page_tree(&PageInput {
                    run: &run,
                    jobs: &jobs,
                    selected: selected.as_deref(),
                    log: log.as_deref(),
                    now_ms: now,
                    phone: false,
                    busy: self.busy,
                    repository: specimen["repository"].as_str(),
                    pull_request: specimen["pullRequest"].as_object().and_then(|pr| Some((pr["number"].as_i64()?, pr["base"].as_str()?))),
                    author: specimen["author"].as_str(),
                    first: None,
                    may_first: false,
                    job_open: false,
                    filter: &self.filter,
                    anchor: self.anchor_of(selected.as_deref()),
                    context: context.as_ref(),
                    runner_label: &|job| job.runner_device_id.clone(),
                }))
            }
            Source::Live(run_id) => {
                let store = Store::try_global(cx)?;
                let collections = store.collections().clone();
                let run = collections.ci_runs.read(cx).get(&run_id).cloned()?;
                let synced: Vec<CiJobRow> = collections.ci_jobs.read(cx).in_group(&run_id).cloned().collect();
                if run.state != "pending" {
                    self.read_jobs(&run_id, cx);
                }
                let read: &[CiJobRow] = self.read_jobs.as_ref().filter(|(id, _)| *id == run_id).map(|(_, jobs)| jobs.as_slice()).unwrap_or(&[]);
                let jobs = model::union_jobs(synced, read);
                let selected = model::ci_default_job(&jobs, self.requested.as_deref());
                let log = selected.as_ref().and_then(|id| self.logs.get(id)).map(|log| log.text.clone());
                let pull_request: Option<(i64, String)> = run
                    .pull_request_id
                    .as_deref()
                    .and_then(|id| collections.pull_requests.read(cx).get(id).and_then(|pr| Some((pr.number?, pr.base.clone().unwrap_or_default()))));
                // #EXP-2994: only our own runners' order can be changed.
                let live = run
                    .pull_request_id
                    .as_deref()
                    .filter(|_| run.provider.as_deref() != Some("github"))
                    .and_then(|id| collections.pull_requests.read(cx).get(id))
                    .filter(|pr| pr.is_open() || pr.is_draft());
                let first = live.and_then(|pr| crate::pr_checks::checks_first_of(pr, cx));
                let may_first = live.and_then(|pr| pr.team_id.as_deref()).is_some_and(|team_id| crate::settings::is_owner(cx, team_id))
                    && (first.is_some() || run.state == "pending");
                let author: Option<String> = run
                    .created_by_user_id
                    .as_deref()
                    .and_then(|id| collections.users.read(cx).get(id).and_then(|user| user.name.clone()))
                    .filter(|name| !name.is_empty());
                let repository = run.repository_id.as_deref().and_then(|id| crate::ci_page::repo_full_name(id, cx));
                let context = run_context(&run, &jobs, cx);
                let devices = collections.devices.read(cx);
                let label = |job: &CiJobRow| {
                    let device = devices.get(job.runner_device_id.as_deref()?)?;
                    device.label.clone()
                };
                let page = page_tree(&PageInput {
                    run: &run,
                    jobs: &jobs,
                    selected: selected.as_deref(),
                    log: log.as_deref(),
                    now_ms: crate::session_data::now_ms(),
                    phone: false,
                    busy: self.busy,
                    repository: repository.as_deref(),
                    pull_request: pull_request.as_ref().map(|(number, base)| (*number, base.as_str())),
                    author: author.as_deref(),
                    first: first.as_ref(),
                    may_first,
                    job_open: false,
                    filter: &self.filter,
                    anchor: self.anchor_of(selected.as_deref()),
                    context: Some(&context),
                    runner_label: &label,
                });
                if let Some(job) = selected.as_ref().and_then(|id| jobs.iter().find(|job| &job.id == id)) {
                    if job.status != "queued" || job.log_key.is_some() {
                        let id = job.id.clone();
                        self.tail_log(&id, cx);
                    }
                }
                Some(page)
            }
        }
    }
}

impl Render for CiRunView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "CiRunView").entered();
        let tree = match self.page(cx) {
            Some(tree) => tree,
            // Not synced (yet): skeleton rows (feedback-states.json).
            None => json!({
                "id": model::test_id("page"),
                "component": "Skeleton",
                "props": {"rows": 6},
            }),
        };
        show(&self.view, &mut self.last, tree, cx);
        // #EXP-2169 ("one look"): the device page's gutter, the wide column
        // (web `pageFrameClass(true)`; the log needs the room).
        let column = gpui_component::v_flex().child(self.view.clone());
        crate::scroll_pane::page_scaffold_with("ci-run-page", &self.scroll, column, crate::scroll_pane::PAGE_COLUMN_WIDE_W, window, cx)
    }
}

// ---------------------------------------------------------------------------
// The runner section
// ---------------------------------------------------------------------------

/// What the runner section shows (pure; [`runner_tree`] draws it).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RunnerModel {
    /// `web` | `web-mobile` | `desktop` | `ios` | `android`.
    pub client: String,
    pub caps: Vec<String>,
    /// The device's `desktop` | `server`.
    pub kind: Option<String>,
    pub platform: Option<String>,
    pub settings: RunnerSettings,
    pub owner: bool,
    /// The last labels entry was refused (copy.labels.invalid).
    pub refused: bool,
}

/// The section's events (web `RUNNER_EVENTS`).
pub(crate) const EVENT_ENABLED: &str = "runner-enabled";
pub(crate) const EVENT_LABELS: &str = "runner-labels";
pub(crate) const EVENT_SLOTS: &str = "runner-slots";
pub(crate) const EVENT_TIMEOUT: &str = "runner-timeout";
pub(crate) const EVENT_MEMORY: &str = "runner-memory";
pub(crate) const EVENT_PAUSE: &str = "runner-pause";

/// The pointer the ChipInput's `values` is bound to (the host writes the
/// normalized list back, so a refused entry leaves the field).
pub(crate) const LABELS_PATH: &str = "/labels";

fn change(name: &str) -> Value {
    json!({"change": {"event": {"name": name}}})
}

/// #EXP-2511 / #EXP-2519 (one card level): a runner notice is an inline
/// row of its card (the type's glyph and tone, the title over the muted
/// message), never a framed Alert; inset by the SettingsRow's `$spacing.md`
/// so the glyph lines up with the label under it (web `runnerInlineNotice`).
pub(crate) fn runner_inline_notice(nid: &str, notice: model::RunnerNotice) -> Value {
    let key = format!("notice.{}", notice.id());
    let warning = model::runner_copy(&format!("{key}.type")) == "warning";
    json!({
        "id": nid,
        "component": "Box",
        "style": {"display": "flex", "flexDirection": "row", "alignItems": "flex-start", "gap": "$spacing.sm", "paddingHorizontal": "$spacing.md", "paddingVertical": "$spacing.md"},
        "children": [
            {"id": format!("{nid}-icon"), "component": "Icon", "props": {"name": if warning { "ui-warning" } else { "ui-info" }, "size": "sm", "tone": if warning { "warning" } else { "info" }}},
            {"id": format!("{nid}-body"), "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": "$spacing.xxs", "flexGrow": 1, "minWidth": 0}, "children": [
                {"id": format!("{nid}-title"), "component": "Text", "props": {"text": model::runner_copy(&format!("{key}.title")), "variant": "label"}},
                {"id": format!("{nid}-message"), "component": "Text", "props": {"text": model::runner_copy(&format!("{key}.message")), "variant": "muted"}},
            ]},
        ],
    })
}

/// The section as ONE document (runner-settings.json LAYOUT; node for node
/// web's `runnerSectionTree`, ci-run-view.json).
pub(crate) fn runner_tree(runner: &RunnerModel) -> Value {
    let id = model::runner_test_id;
    let copy = model::runner_copy;
    let (kind, platform) = (runner.kind.as_deref(), runner.platform.as_deref());
    // #EXP-2816: a device that can't run CI (its runner off) gets one muted
    // line instead of the section.
    if model::runner_unsupported(kind, platform) && !runner.settings.enabled {
        return json!({"id": id("section"), "component": "Text", "props": {"text": copy("unavailable"), "variant": "muted"}});
    }
    let disabled = !runner.owner;
    let mut children = Vec::new();
    if let Some(notice) = model::runner_notice(&runner.client, &runner.caps, kind, platform) {
        children.push(runner_inline_notice("runner-notice", notice));
    }
    // #EXP-2305 (device-sharing.json): no on/off switch: the device's
    // Teams › CI picker turns the runner on; this section holds its settings.
    if runner.settings.enabled {
        let limits = &model::RUNNER_SETTINGS["limits"];
        let suggestions: Vec<Value> = model::runner_os_label(runner.platform.as_deref())
            .map(|os| json!({"label": os, "value": os}))
            .into_iter()
            .collect();
        // #EXP-2519: every field is a SettingsRow (the row is the label; the
        // control shows none of its own), the compact control trailing.
        let field_row = |row: &str, label: &str, stack_below: &str, control: Vec<Value>| {
            json!({"id": row, "component": "SettingsRow", "props": {"label": label, "stackBelow": stack_below}, "children": control})
        };
        let mut labels = vec![json!({
            "id": id("labels"),
            "component": "ChipInput",
            "props": {
                "name": id("labels"),
                "values": {"@path": LABELS_PATH},
                "placeholder": copy("labels.placeholder"),
                "max": limits["labels"],
                "suggestions": suggestions,
                "disabled": disabled,
            },
            "on": change(EVENT_LABELS),
        })];
        if runner.refused {
            labels.push(json!({
                "id": "runner-labels-invalid",
                "component": "Text",
                "props": {"text": copy("labels.invalid"), "variant": "caption", "tone": "danger"},
            }));
        }
        children.push(field_row("runner-labels-row", copy("labels.label"), "sm", labels));
        children.push(field_row("runner-slots-row", copy("slots"), "never", vec![json!({
            "id": id("slots"),
            "component": "NumberField",
            "props": {
                "label": "",
                "name": id("slots"),
                "value": runner.settings.slots,
                "min": limits["slots"]["min"],
                "max": limits["slots"]["max"],
                "step": 1,
                "disabled": disabled,
            },
            "on": change(EVENT_SLOTS),
        })]));
        children.push(field_row("runner-timeout-row", copy("timeout"), "never", vec![json!({
            "id": id("timeout"),
            "component": "Select",
            "props": {
                "name": id("timeout"),
                "options": model::RUNNER_SETTINGS["timeoutOptions"],
                "value": runner.settings.timeout_min.to_string(),
                "disabled": disabled,
            },
            "on": change(EVENT_TIMEOUT),
        })]));
        children.push(field_row("runner-memory-row", copy("memory"), "never", vec![json!({
            "id": id("memory"),
            "component": "Select",
            "props": {
                "name": id("memory"),
                "options": model::RUNNER_SETTINGS["memoryOptions"],
                "value": runner.settings.memory_max_mb.to_string(),
                "disabled": disabled,
            },
            "on": change(EVENT_MEMORY),
        })]));
        children.push(json!({
            "id": "runner-pause-row",
            "component": "SettingsRow",
            "props": {"label": copy("pause")},
            "children": [{
                "id": id("pause"),
                "component": "Switch",
                "props": {"label": "", "name": id("pause"), "checked": runner.settings.pause_when_busy, "disabled": disabled},
                "on": change(EVENT_PAUSE),
            }],
        }));
    }
    json!({
        "id": id("section"),
        "component": "Section",
        "props": {"title": copy("section")},
        "children": children,
    })
}

/// A ChipInput's entries as stored: each through `normalizeLabel`,
/// duplicates dropped, at most `limits.labels`; `true` = an entry was
/// refused (web `runnerLabelsFrom`).
pub(crate) fn runner_labels_from(entries: &[String]) -> (Vec<String>, bool) {
    let mut labels: Vec<String> = Vec::new();
    let mut refused = false;
    for entry in entries {
        match model::normalize_runner_label(entry) {
            None => refused = true,
            Some(label) if !labels.contains(&label) && labels.len() < model::runner_max_labels() => labels.push(label),
            Some(_) => {}
        }
    }
    (labels, refused)
}

/// The settings a control event writes (`None` = nothing to write) and
/// whether a labels entry was refused (web `runnerSettingsAfter`).
pub(crate) fn runner_settings_after(current: &RunnerSettings, event: &str, payload: &Value) -> (Option<RunnerSettings>, bool) {
    match event {
        EVENT_ENABLED => match payload["checked"].as_bool() {
            Some(checked) => ((checked != current.enabled).then(|| RunnerSettings { enabled: checked, ..current.clone() }), false),
            None => (None, false),
        },
        EVENT_LABELS => match payload["values"].as_array() {
            Some(values) => {
                let entries: Vec<String> =
                    values.iter().map(|value| value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string())).collect();
                let (labels, refused) = runner_labels_from(&entries);
                ((labels != current.labels).then(|| RunnerSettings { labels, ..current.clone() }), refused)
            }
            None => (None, false),
        },
        EVENT_SLOTS => match payload["value"].as_f64().filter(|value| value.is_finite()) {
            Some(value) => {
                let (min, max) = model::runner_slot_limits();
                let slots = (value.round() as i64).clamp(min as i64, max as i64) as u32;
                ((slots != current.slots).then(|| RunnerSettings { slots, ..current.clone() }), false)
            }
            None => (None, false),
        },
        EVENT_TIMEOUT => match payload["value"].as_str() {
            Some(value) => {
                let known = model::runner_timeout_options().iter().any(|(option, _)| option == value);
                let timeout = value.parse::<u32>().ok().filter(|timeout| known && *timeout != current.timeout_min);
                (timeout.map(|timeout_min| RunnerSettings { timeout_min, ..current.clone() }), false)
            }
            None => (None, false),
        },
        EVENT_MEMORY => match payload["value"].as_str() {
            Some(value) => {
                let known = model::runner_memory_options().iter().any(|(option, _)| option == value);
                let memory = value.parse::<u32>().ok().filter(|mb| known && *mb != current.memory_max_mb);
                (memory.map(|memory_max_mb| RunnerSettings { memory_max_mb, ..current.clone() }), false)
            }
            None => (None, false),
        },
        EVENT_PAUSE => match payload["checked"].as_bool() {
            Some(checked) => {
                ((checked != current.pause_when_busy).then(|| RunnerSettings { pause_when_busy: checked, ..current.clone() }), false)
            }
            None => (None, false),
        },
        _ => (None, false),
    }
}

/// `ci.setRunner`'s input: `device`'s WHOLE settings as `settings`
/// (the runner section and the device-setup block's switches, #EXP-2175).
pub(crate) fn runner_write(device: &DeviceRow, settings: &RunnerSettings) -> api::ci::RunnerSettingsInput {
    api::ci::RunnerSettingsInput {
        device_id: device.device_id.clone().unwrap_or_default(),
        enabled: Some(settings.enabled),
        labels: settings.labels.clone(),
        slots: settings.slots,
        timeout_min: settings.timeout_min,
        memory_max_mb: settings.memory_max_mb,
        pause_when_busy: settings.pause_when_busy,
    }
}

/// The section's input: the device and who looks.
#[derive(Clone, PartialEq)]
pub(crate) struct RunnerInput {
    pub device: DeviceRow,
    pub owner: bool,
    /// ci-run.json-free specimen: writes stay local.
    pub specimen: bool,
}

/// The CI runner section of a device's settings.
pub(crate) struct RunnerSection {
    input: Option<RunnerInput>,
    /// The settings as last written here, until the row echoes them.
    pending: Option<RunnerSettings>,
    refused: bool,
    part: Part,
    last_data: Value,
}

impl RunnerSection {
    pub(crate) fn new(surface_id: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let part = Part::mounted(surface_id, Self::actions(cx), window, cx);
        Self { input: None, pending: None, refused: false, part, last_data: Value::Null }
    }

    /// #EDE-359: kept for a page's document (no view of its own).
    pub(crate) fn headless(cx: &mut Context<Self>) -> Self {
        let part = Part::headless(Self::actions(cx));
        Self { input: None, pending: None, refused: false, part, last_data: Value::Null }
    }

    fn actions(cx: &mut Context<Self>) -> Rc<dyn Fn(ActionEvent, &mut App)> {
        let weak = cx.entity().downgrade();
        Rc::new(move |event, cx| {
            let _ = weak.update(cx, |this, cx| this.on_action(event, cx));
        })
    }

    pub(crate) fn part(&self) -> &Part {
        &self.part
    }

    /// The document as the input reads now.
    pub(crate) fn sync(&mut self, cx: &mut Context<Self>) {
        if let Some(runner) = self.model() {
            let data = json!(runner.settings.labels);
            self.part.show(runner_tree(&runner), cx);
            if data != self.last_data {
                self.last_data = data.clone();
                self.part.set_data(LABELS_PATH, data, cx);
            }
        }
    }

    /// The device to show (every render of the host).
    pub(crate) fn set_input(&mut self, input: RunnerInput, cx: &mut Context<Self>) {
        if self.input.as_ref() == Some(&input) {
            return;
        }
        let synced = model::runner_settings(input.device.runner.as_ref());
        if self.pending.as_ref() == Some(&synced) {
            self.pending = None;
        }
        self.input = Some(input);
        cx.notify();
    }

    fn settings(&self) -> RunnerSettings {
        self.pending
            .clone()
            .or_else(|| self.input.as_ref().map(|input| model::runner_settings(input.device.runner.as_ref())))
            .unwrap_or_else(|| model::runner_settings(None))
    }

    fn on_action(&mut self, event: ActionEvent, cx: &mut Context<Self>) {
        let Some(input) = self.input.clone() else { return };
        if !input.owner {
            return;
        }
        let current = self.settings();
        let (next, refused) = runner_settings_after(&current, &event.name, &event.context);
        if event.name == EVENT_LABELS {
            self.refused = refused;
            // The stored list goes back into the field: a refused entry leaves it.
            let labels = next.as_ref().map(|next| next.labels.clone()).unwrap_or(current.labels);
            self.part.set_data(LABELS_PATH, json!(labels), cx);
        }
        let Some(next) = next else {
            cx.notify();
            return;
        };
        self.pending = Some(next.clone());
        cx.notify();
        if input.specimen {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else { return };
        // #EXP-2305: the section never sends `enabled` (Teams › CI owns it).
        let write = api::ci::RunnerSettingsInput { enabled: None, ..runner_write(&input.device, &next) };
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let result = cx.background_executor().spawn(async move { api::ci::set_runner(&trpc, &write) }).await;
            if let Err(err) = result {
                let _ = this.update(cx, |this, cx| {
                    this.pending = None;
                    crate::action_error::failed_action_err("save", "the CI runner", &err, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn model(&self) -> Option<RunnerModel> {
        let input = self.input.as_ref()?;
        Some(RunnerModel {
            client: "desktop".into(),
            caps: input.device.cap_ids(),
            kind: input.device.kind.clone(),
            platform: input.device.platform.clone(),
            settings: self.settings(),
            owner: input.owner,
            refused: self.refused,
        })
    }
}

impl Render for RunnerSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "RunnerSection").entered();
        self.sync(cx);
        div().w_full().min_w_0().children(self.part.view())
    }
}

/// runner-settings.json `specimen`.
pub(crate) fn runner_specimen_input() -> RunnerInput {
    let fixture = &*model::RUNNER_SETTINGS;
    let specimen = &fixture["specimen"];
    let device = &specimen["device"];
    let row: DeviceRow = serde_json::from_value(json!({
        "id": device["id"],
        "device_id": device["id"],
        "label": device["label"],
        "kind": device["kind"],
        "platform": device["platform"],
        "caps": device["caps"],
        "runner": device["runner"],
    }))
    .expect("the specimen device hydrates");
    RunnerInput {
        device: row,
        owner: specimen["owner"].as_bool().unwrap_or(true),
        specimen: true,
    }
}

/// #EXP-2816: runner-settings.json `specimen.unsupported` (its runner off).
pub(crate) fn runner_unsupported_specimen_input() -> RunnerInput {
    let specimen = &model::RUNNER_SETTINGS["specimen"];
    let device = &specimen["unsupported"];
    let row: DeviceRow = serde_json::from_value(json!({
        "id": "d2",
        "device_id": "d2",
        "label": "",
        "kind": device["kind"],
        "platform": device["platform"],
        "caps": device["caps"],
        "runner": null,
    }))
    .expect("the unsupported specimen device hydrates");
    RunnerInput { device: row, owner: specimen["owner"].as_bool().unwrap_or(true), specimen: true }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW_FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/ci-run-view.json");

    fn view_fixture() -> Value {
        serde_json::from_str(VIEW_FIXTURE).expect("ci-run-view.json parses")
    }

    /// Numbers as f64 (`2` == `2.0`), so a tree compares node for node.
    fn normalized(value: &Value) -> Value {
        match value {
            Value::Number(number) => json!(number.as_f64().unwrap_or_default()),
            Value::Array(items) => Value::Array(items.iter().map(normalized).collect()),
            Value::Object(map) => Value::Object(map.iter().map(|(key, value)| (key.clone(), normalized(value))).collect()),
            other => other.clone(),
        }
    }

    /// The first path where `got` and `want` part (for a readable failure).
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

    fn assert_same(name: &str, got: &Value, want: &Value) {
        let (got, want) = (normalized(got), normalized(want));
        if let Some(drift) = first_drift("", &got, &want) {
            panic!("{name}: {drift}");
        }
    }

    fn page_of(case: &Value) -> Value {
        let model_json = &case["model"];
        let run = model::fixture_run(&model_json["run"]);
        let jobs = model::fixture_jobs(&model_json["jobs"]);
        let now = case["now"].as_str().and_then(domain::instant::parse_instant).unwrap();
        // #EXP-2214: the model's `context` (ci-page.json `ciRunContext`).
        let context: Option<domain::ci_page::CiRunContext> = serde_json::from_value(model_json["context"].clone()).ok();
        page_tree(&PageInput {
            run: &run,
            jobs: &jobs,
            selected: case["selected"].as_str(),
            log: case["log"].as_str(),
            now_ms: now,
            phone: case["phone"].as_bool() == Some(true),
            busy: case["busy"].as_str(),
            repository: model_json["repository"].as_str(),
            pull_request: model_json["pullRequest"].as_object().and_then(|pr| Some((pr["number"].as_i64()?, pr["base"].as_str()?))),
            author: model_json["author"].as_str(),
            first: serde_json::from_value::<Option<domain::pr_checks::ChecksFirst>>(model_json["first"].clone()).unwrap().as_ref(),
            may_first: model_json["mayFirst"] == true,
            job_open: case["jobOpen"].as_bool() == Some(true),
            filter: case["filter"].as_str().unwrap_or_default(),
            anchor: case["anchor"].as_str(),
            context: context.as_ref(),
            runner_label: &|job| job.runner_device_id.clone(),
        })
    }

    fn settings_of(value: &Value) -> RunnerSettings {
        model::runner_settings(Some(value))
    }

    fn settings_json(settings: &RunnerSettings) -> Value {
        json!({
            "enabled": settings.enabled,
            "labels": settings.labels,
            "slots": settings.slots,
            "timeoutMin": settings.timeout_min,
            "memoryMaxMb": settings.memory_max_mb,
            "pauseWhenBusy": settings.pause_when_busy,
        })
    }

    /// #EXP-2665: ci-run-view.json `detailCases` — the run page node for
    /// node as web builds it (the JobGraph, ONE LogView, no Fix). The
    /// pre-#EXP-2665 `ciRun` cases are the phones' until they move.
    #[test]
    fn the_run_page_replays_ci_run_view() {
        let fixture = view_fixture();
        let cases = fixture["detailCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            assert_same(case["name"].as_str().unwrap_or("ciRun"), &page_of(case), &case["tree"]);
        }
    }

    /// ci-run-view.json `runner`.
    #[test]
    fn the_runner_section_replays_ci_run_view() {
        let fixture = view_fixture();
        for case in fixture["runner"].as_array().unwrap() {
            let runner = RunnerModel {
                client: case["client"].as_str().unwrap().to_string(),
                caps: case["caps"].as_array().unwrap().iter().filter_map(|cap| cap.as_str().map(str::to_string)).collect(),
                kind: case["kind"].as_str().map(str::to_string),
                platform: case["platform"].as_str().map(str::to_string),
                settings: settings_of(&case["settings"]),
                owner: case["owner"].as_bool() == Some(true),
                refused: case["refused"].as_bool() == Some(true),
            };
            assert_same(case["name"].as_str().unwrap_or("runner"), &runner_tree(&runner), &case["tree"]);
        }
    }

    /// ci-run-view.json `after`: a control event → the settings to write.
    #[test]
    fn the_settings_change_rule_replays_ci_run_view() {
        let fixture = view_fixture();
        let cases = fixture["after"].as_array().unwrap();
        assert!(!cases.is_empty());
        for (index, case) in cases.iter().enumerate() {
            let (settings, refused) =
                runner_settings_after(&settings_of(&case["current"]), case["event"].as_str().unwrap(), &case["payload"]);
            let got = json!({"settings": settings.as_ref().map(settings_json), "refused": refused});
            let want = json!({"settings": case["settings"], "refused": case["refused"]});
            assert_same(&format!("after[{index}] {}", case["event"]), &got, &want);
        }
    }

    fn parses(tree: &Value) {
        let nested: eui_core::NestedNode = serde_json::from_value(tree.clone()).expect("a nested node");
        let mut surface = eui_core::surface::Surface::new("ci", Default::default());
        let outcome = surface.set_nested(nested);
        let errors: Vec<_> = outcome.issues.iter().filter(|issue| format!("{issue:?}").contains("nknown")).collect();
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn every_fixture_tree_mounts() {
        let fixture = view_fixture();
        for case in fixture["detailCases"].as_array().unwrap().iter().chain(fixture["runner"].as_array().unwrap()) {
            parses(&case["tree"]);
        }
    }

    #[test]
    fn the_runner_specimen_is_the_owner_on_mint() {
        let input = runner_specimen_input();
        assert!(input.owner);
        assert_eq!(model::runner_settings(input.device.runner.as_ref()).slots, 2);
    }

    /// #EXP-2816: the desktop app on Windows, its runner off = one muted line.
    #[test]
    fn an_unsupported_device_is_one_muted_line() {
        let input = runner_unsupported_specimen_input();
        let runner = RunnerModel {
            client: "desktop".into(),
            caps: input.device.cap_ids(),
            kind: input.device.kind.clone(),
            platform: input.device.platform.clone(),
            settings: model::runner_settings(None),
            owner: input.owner,
            refused: false,
        };
        assert_eq!(
            runner_tree(&runner),
            json!({"id": "runner-settings", "component": "Text", "props": {"text": "CI is only available on Linux.", "variant": "muted"}})
        );
    }
}
