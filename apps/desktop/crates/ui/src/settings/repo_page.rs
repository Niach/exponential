//! #EXP-1616 THE REPO PAGE (repo-page.json, its `$comment` is the ×4 spec):
//! Settings › Repositories › one repository, and its own work tab. #EXP-2169
//! ("one look"): the device page's entity heading (the repositories glyph +
//! the repo's full name, no back) over a genUI document: the `Tabs{pill}` of
//! `domain::repo_page::REPO_PAGE.tabs`:
//!
//! - Code (#EXP-2227, the default per `repo_tab`) and Commits:
//!   `domain::code_view`'s trees (code-view.json) over the tRPC code reads,
//!   the route state and its events in [`super::repo_code`]; keys `t` Go to
//!   file, `y` the view at the commit sha, `b` Blame, Esc closes Go to file;
//! - Pull requests: `Section{tree}` of `repo_pr_tree` rows over the synced
//!   `pull_requests` (`Row{depth, identifier, title, subtitle}`, the checks
//!   `Chip{dot}` and the merge-train pill as its trailing meta);
//! - Runs (#EXP-2665, ci-page-view.json `runsCases` with `repositoryId`):
//!   the CI page's runs list of this repository (`ci_page::runs_tree`, no
//!   Repository picker; the filter bound at `/pane/runsFilter`); a row opens
//!   the CI run page;
//! - Branches: `repo_branches` rows (`repositories.branches` for eCode,
//!   `repositories.listBranches` names for GitHub);
//! - Settings: `SettingsRow`s (provider, default branch, clone URL,
//!   backups + Restore… behind an `AlertDialog`), the `Sync with GitHub`
//!   `Section` (#EXP-2176: the mode `Select`, its URL, a non-GitHub remote's
//!   deploy token, Last synced and a failure's `Alert`), then the `CI`
//!   `Section` (repo-ci.json): the pipelines' `Row`s with the
//!   checks `Chip{dot}`, the required checks `ChipInput` and the switches,
//!   then the `Secrets` `Section` (#EXP-2532: a `Row` per secret, delete
//!   behind an `AlertDialog`, Add secret = the Section's action opening a
//!   `Dialog` with a password `Input`). Only the repo's managers (its
//!   sharer or a team owner) change anything (`ci.repoSettings`,
//!   `ci.setRepoConfig`, `ci.setSecret`, `ci.deleteSecret`).
//!
//! The tree is rebuilt whenever its data moves (the voice pane's way); the
//! tab, the sync drafts, the switches and the alerts stay bound at `/pane`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{div, App, AppContext as _, ClipboardItem, Entity, InteractiveElement as _, IntoElement, ParentElement, Render, Styled, Subscription, Window};
use serde_json::{json, Value};
use sync::Store;

use eui_gpui::binding::Binding;
use eui_gpui::view::SurfaceView;

use domain::repo_ci;
use domain::repo_page::{repo_branches, repo_pr_focus, repo_sync_modes, repo_sync_needs_token, RepoBranch, RepoPr, REPO_PAGE};
use domain::rows::{CiJobRow, CiRunRow, PullRequestRow};

use crate::navigation::{settings_team_id, Navigation};
use crate::queries;

use super::doc::{failed_state, mount_with, IdeToasts, Ink};
use super::repositories::{fetch_repositories, RepoRow};
use super::SettingsSection;

/// The dev drive's prefix: `name:<name>` = the repo whose full name ends in
/// `/<name>` (`EXP_DEV_SETTINGS=repo:<name>`; `repo:<name>:<tab>` opens
/// that tab, the view-catalog's `repo-runs` / `repo-ci` drives; #EXP-2227
/// `repo:<name>:code`, `…:tree:<path>`, `…:blob:<path>`, `…:blame:<path>`,
/// `…:find`, `…:commits[:<path>]` open the Code / Commits states).
pub(crate) const BY_NAME: &str = "name:";

/// What the page fetched (`None` = still loading).
#[derive(Clone, Default)]
struct Fetched {
    /// The resolved repository (`Err` = the list failed or no such repo).
    repo: Option<Result<RepoRow, String>>,
    branches: Option<Result<Vec<RepoBranch>, String>>,
    /// eCode only (`repositories.settings`).
    settings: Option<Result<api::repositories::RepoSettings, String>>,
    /// #EXP-1617: `ci.repoSettings` (the CI config and the secret names).
    ci: Option<Result<api::ci::RepoCiSettings, String>>,
}

/// #EXP-2652: what [`PrRows`] are derived from.
#[derive(Clone, PartialEq)]
struct PrKey {
    repo: String,
    /// `pull_requests`.
    revision: u64,
    branches: Option<Result<Vec<RepoBranch>, String>>,
    default_branch: String,
    focus: Option<i64>,
}

/// #EXP-2652: the PR tree and the branches of [`RepoPage::data`].
struct PrRows {
    pulls: Vec<Value>,
    branches: Value,
    /// #PERF-27: the branch pickers' names (the default one first).
    names: Vec<String>,
}

/// #PERF-27: what a render's data is made of: the page's small part, compared
/// whole, and its rows (thousands of PRs, branches, runs) as their memos
/// hold them, compared by identity. A render with nothing changed (a switch
/// back to the kept page, a navigation, a row write elsewhere) neither copies
/// nor compares the rows.
#[derive(Clone)]
struct DataParts {
    head: Value,
    rows: Option<(Rc<PrRows>, Rc<CiRows>)>,
    runs: Option<Rc<Value>>,
}

impl DataParts {
    fn same(&self, other: &Self) -> bool {
        let rows = match (&self.rows, &other.rows) {
            (Some((a, b)), Some((c, d))) => Rc::ptr_eq(a, c) && Rc::ptr_eq(b, d),
            (None, None) => true,
            _ => false,
        };
        let runs = match (&self.runs, &other.runs) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        rows && runs && self.head == other.head
    }

    /// The whole data [`document`] reads.
    fn assemble(&self) -> Value {
        let mut data = self.head.clone();
        if let Some((prs, ci)) = &self.rows {
            data["pulls"] = Value::Array(prs.pulls.clone());
            data["branches"] = prs.branches.clone();
            data["branchNames"] = json!(prs.names);
            data["pipelines"] = Value::Array(ci.pipelines.clone());
            data["runsTree"] = self.runs.as_deref().cloned().unwrap_or(Value::Null);
        }
        data
    }
}

/// #EXP-2652: what [`CiRows`] are derived from.
#[derive(Clone, PartialEq)]
struct CiKey {
    repo: String,
    /// `ci_runs`, `ci_jobs`.
    revisions: [u64; 2],
    /// The CI config's required checks and (#EXP-2724) the server's check
    /// names (`None` = not loaded).
    required: Option<(Vec<String>, Vec<String>)>,
}

/// #EXP-2652: the pipelines and the required checks' suggestions of
/// [`RepoPage::data`], over the rows [`RepoPage::ci_rows`] read.
struct CiRows {
    pipelines: Vec<Value>,
    suggestions: Option<Vec<Value>>,
    runs: Vec<CiRunRow>,
    jobs: Vec<CiJobRow>,
}

/// #EXP-2652: what the Runs tab's tree is built from.
#[derive(Clone, PartialEq)]
struct RunsKey {
    repo: String,
    /// Every table the CI page reads (a pinned page: none, its runs
    /// change only with [`RepoPage::show`]).
    revisions: Vec<u64>,
    filter: domain::ci_page::CiRunsFilter,
    second: i64,
}

/// A pinned state (the headless bench, the `repo-runs` / `repo-ci`
/// specimens).
pub(crate) struct RepoPageShot {
    pub repo: Value,
    pub owner: bool,
    pub tab: &'static str,
    pub pulls: Vec<PullRequestRow>,
    pub branches: Option<Vec<(&'static str, &'static str)>>,
    pub settings: Option<Value>,
    pub runs: Vec<CiRunRow>,
    pub jobs: Vec<CiJobRow>,
    /// `ci.repoSettings`'s answer.
    pub ci: Option<Value>,
    /// The clock of a running run's duration (`None` = the real one).
    pub now_ms: Option<i64>,
}

/// The rows a pinned page shows instead of the synced ones.
struct Pinned {
    owner: bool,
    pulls: Vec<PullRequestRow>,
    runs: Vec<CiRunRow>,
    jobs: Vec<CiJobRow>,
    now_ms: Option<i64>,
}

pub struct RepoPage {
    nav: Entity<Navigation>,
    /// The repository id, or [`BY_NAME`]`<name>`.
    key: String,
    fetched: Fetched,
    started: bool,
    /// The data the current tree was built from, and its parts.
    built: Option<Value>,
    /// #EXP-2976: the look `built` is drawn in.
    built_light: bool,
    built_from: Option<DataParts>,
    /// #EXP-2652: the rows' part of the data and the Runs tab's tree, with
    /// what they were derived from: a render with the same inputs (a frame
    /// the window asked for, a tab switch, a sync draft) reuses them.
    derived_prs: RefCell<Option<(PrKey, Rc<PrRows>)>>,
    derived_ci: RefCell<Option<(CiKey, Rc<CiRows>)>>,
    runs_built: RefCell<Option<(RunsKey, Rc<Value>)>>,
    /// The gate's counts: renders, PR rows derived, Runs trees built, CI
    /// rows derived, whole data assembled (#PERF-27).
    #[cfg(test)]
    counts: std::cell::Cell<[u32; 5]>,
    shot: Option<Pinned>,
    binding: Entity<Binding<Value>>,
    view: Entity<SurfaceView>,
    /// #EXP-2171: drawn as its own work tab ([`RepoScreen`]), not inside
    /// Settings: back goes back, a removal lands on Home.
    screen: bool,
    /// #EXP-2227: the Code + Commits tabs' route state and reads.
    code: super::repo_code::CodeState,
    /// #EXP-2742 (repo-page.json `focusCases`): a link's PR, highlighted on
    /// Pull requests (a merged or closed one shown last).
    focus_pr: Option<i64>,
    /// #EXP-2742: the focused PR's row still to scroll into view.
    reveal_pr: bool,
    /// The tab was asked for (a drive, a menu, a pick): the empty-repository
    /// fallback to Pull requests (`repo_tab`) leaves it alone.
    tab_explicit: bool,
    /// #EXP-2227: the page's own focus, so the Code keys reach it with no
    /// field focused (a click on the page that focused nothing takes it).
    focus: gpui::FocusHandle,
    /// #EXP-2234: the scroller the page sits in (the work tab's, Settings'
    /// detail column): a deep link's selection scrolls it.
    outer: Option<gpui::ScrollHandle>,
    /// #EXP-2234: a selection that came from outside (a `blob/…#L16-L22`
    /// link), scrolled into view once its line is laid out.
    reveal: Option<String>,
    /// #EXP-2235: Go to file just opened: its search field takes the focus
    /// once it is laid out.
    focus_find: bool,
    /// Extra draws `settle_code` asked for (a cap, should a node never show).
    settle_tries: u8,
    _subscriptions: Vec<Subscription>,
}

/// #EXP-2234: where a deep link's reveal stands after a draw.
enum Reveal {
    /// The line shows (or there is nothing to scroll).
    Done,
    /// The scroller moved, or has not grown to the page yet: check again.
    Scrolled,
    /// No line laid out yet.
    NotLaidOut,
}

const PATH: &str = "/pane";

#[cfg(test)]
thread_local! {
    /// #EXP-2652: the repo page bench's branches (no server): its sections
    /// load these at once.
    pub(crate) static BENCH_BRANCHES: std::cell::RefCell<Option<Vec<RepoBranch>>> = const { std::cell::RefCell::new(None) };
    /// #PERF-27: the bench's Code reads answer from code-view.json's world.
    pub(crate) static BENCH_CODE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// #EXP-2171: a sidebar repository menu's Pull requests / Runs / Settings:
/// the tab the repository's page opens on next (taken once by the page).
/// #EXP-2742: a link's PR, branch or commit too (app-link.json OPENING).
#[derive(Default)]
struct RepoTabRequest(Option<(String, RepoFocus)>);

impl gpui::Global for RepoTabRequest {}

/// #EXP-2742 (app-link.json OPENING): where a link lands on the repo page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RepoFocus {
    /// A tab (`repoTab`); `None` = the page's default.
    Tab(Option<String>),
    /// Pull requests, this PR highlighted (merged and closed too).
    Pull(i64),
    /// The Code tab on this ref.
    Branch(String),
    /// The Commits tab from this commit.
    Commit(String),
}

/// Open repository `id`'s page on `tab` (repo-page.json `repoTab`).
pub(crate) fn request_tab(id: &str, tab: &str, cx: &mut App) {
    request_focus(id, RepoFocus::Tab(Some(tab.to_string())), cx);
}

/// #EXP-2742: open repository `id`'s page on a link's `focus`.
pub(crate) fn request_focus(id: &str, focus: RepoFocus, cx: &mut App) {
    cx.set_global(RepoTabRequest(Some((id.to_string(), focus))));
}

impl RepoPage {
    pub fn new(nav: Entity<Navigation>, key: String, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let mut subscriptions = vec![cx.observe(&nav, |_, _, cx| cx.notify())];
        if let Some(store) = Store::try_global(cx) {
            let collections = store.collections().clone();
            subscriptions.push(cx.observe(&collections.pull_requests, |_, _, cx| cx.notify()));
            subscriptions.push(cx.observe(&collections.ci_runs, |_, _, cx| cx.notify()));
            subscriptions.push(cx.observe(&collections.ci_jobs, |_, _, cx| cx.notify()));
            subscriptions.push(cx.observe(&collections.repositories, |_, _, cx| cx.notify()));
            subscriptions.push(cx.observe(&collections.merge_trains, |_, _, cx| cx.notify()));
            subscriptions.push(cx.observe(&collections.merge_train_events, |_, _, cx| cx.notify()));
        }
        let page = cx.weak_entity();
        let handle = window.window_handle();
        // `name:<name>:<tab>` (the dev drive) opens on that tab.
        // #EXP-2227: `name:<name>:blob:<path>` (…) opens a Code state.
        let mut code = super::repo_code::CodeState::default();
        let (key, tab, tab_explicit) = match key.strip_prefix(BY_NAME).and_then(|rest| rest.split_once(':')) {
            Some((name, rest)) => {
                let tab = match super::repo_code::CodeState::from_drive(rest) {
                    Some((state, tab)) => {
                        code = state;
                        tab
                    }
                    None => domain::repo_page::repo_tab(Some(rest), None),
                };
                (format!("{BY_NAME}{name}"), tab, true)
            }
            None => (key, domain::repo_page::repo_tab(None, None), false),
        };
        let binding = cx.new(|_| {
            let mut binding = Binding::new(
                PATH,
                json!({"tab": tab, "syncMode": "none", "syncUrl": "", "syncToken": "", "syncNeedsToken": false, "syncOptions": [], "restoreOpen": false, "removeOpen": false,
                    "required": [], "githubStatuses": false, "actionsRunners": false, "pullRequestSecrets": false,
                    "secretOpen": false, "secretName": "", "secretValue": "", "secretInvalid": false, "deleteOpen": false, "deleteName": "",
                    "runsFilter": domain::ci_page::CiRunsFilter::default()}),
                |state: &Value, _| state.clone(),
            );
            binding.set_toasts(Rc::new(IdeToasts));
            for name in [
                "retry", "tab", "pr", "copy", "branch", "restore", "restore_confirm", "restore_cancel", "sync_mode", "sync_url_edit", "sync_url_save", "sync_token_edit", "sync_token_save",
                crate::ci_page::EVENT_OPEN_RUN, "required", "ci_switch", "secret_add", "secret_edit", "secret_save", "secret_cancel", "secret_dialog", "secret_delete", "delete_confirm", "delete_cancel",
                "remove", "remove_confirm", "remove_cancel",
            ] {
                let page = page.clone();
                binding.on_action(name, move |_, event, cx| {
                    // `ci-open-run` carries `{run}` (the CI page's rows).
                    let key = event.context.get("key").or_else(|| event.context.get("run")).and_then(Value::as_str).unwrap_or_default().to_string();
                    let payload = event.payload.clone().unwrap_or(Value::Null);
                    let page = page.clone();
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            let _ = page.update(cx, |page, cx| page.action(name, &key, &payload, window, cx));
                        });
                    });
                    None
                });
            }
            // #EXP-2227: the Code + Commits trees' events, their whole context
            // (+ the interaction: a Tree's `load` opens).
            for name in domain::code_view::events::ALL {
                let page = page.clone();
                binding.on_action(name, move |_, event, cx| {
                    let (event, page) = (event.clone(), page.clone());
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            let _ = page.update(cx, |page, cx| page.code_event(&event, window, cx));
                        });
                    });
                    None
                });
            }
            // #EXP-2665: the Runs tab's pickers carry their value.
            for name in [crate::ci_page::EVENT_STATUS, crate::ci_page::EVENT_BRANCH, crate::ci_page::EVENT_EVENT] {
                let page = page.clone();
                binding.on_action(name, move |_, event, cx| {
                    let (event, page) = (event.clone(), page.clone());
                    cx.defer(move |cx| {
                        let _ = page.update(cx, |page, cx| page.ci_event(&event, cx));
                    });
                    None
                });
            }
            binding
        });
        // #EXP-2169: the native tab switcher reads the bound tab.
        subscriptions.push(cx.observe(&binding, |_, _, cx| cx.notify()));
        let view = mount_with("settings-repo", document(&Ink::of(cx), &json!({"phase": "loading"})), &binding, Rc::new(super::repo_code::RepoCodeHost::new(super::doc::ide_plugin(), cx)), true, window, cx);
        let reveal = code.route.selection.clone();
        let focus_find = code.route.kind == domain::code_view::CodeRouteKind::Find;
        Self {
            nav,
            key,
            fetched: Fetched::default(),
            started: false,
            built: None,
            built_light: theme::is_light(),
            built_from: None,
            derived_prs: RefCell::default(),
            derived_ci: RefCell::default(),
            runs_built: RefCell::default(),
            #[cfg(test)]
            counts: Default::default(),
            shot: None,
            binding,
            view,
            screen: false,
            code,
            focus_pr: None,
            reveal_pr: false,
            tab_explicit,
            focus: cx.focus_handle(),
            outer: None,
            reveal,
            focus_find,
            settle_tries: 0,
            _subscriptions: subscriptions,
        }
    }

    /// #EXP-2234: the scroller the page is drawn in.
    pub(crate) fn set_outer_scroll(&mut self, handle: gpui::ScrollHandle) {
        self.outer = Some(handle);
    }

    /// At a render, against the last frame's layout: focus Go to file's
    /// field (#EXP-2235) and scroll a deep link's first selected line into
    /// view (#EXP-2234). Each waits for its read (a render follows the
    /// answer); once the built tree holds its node, a surface a frame
    /// behind gets a few more draws.
    fn settle_code(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        use domain::code_view::CodeRouteKind;
        let on_code = self.binding.read(cx).state()["tab"].as_str() == Some("code");
        let mut again = false;
        if self.focus_find {
            if !on_code || self.code.route.kind != CodeRouteKind::Find {
                self.focus_find = false;
            } else if let Some(id) = self.view.read(cx).placed_nodes().iter().find(|n| !n.removed && n.component == "SearchList" && n.part.as_deref() == Some("search")).map(|n| n.id.clone()) {
                // The core keeps a removed field's text: it opens with the query.
                let query = self.code.query.clone();
                if self.view.update(cx, |view, cx| view.set_field_text(&id, &query, window, cx) && view.focus_field(&id, window, cx)) {
                    self.focus_find = false;
                }
            } else {
                again |= self.built_has("SearchList");
            }
        }
        if let Some(selection) = self.reveal.clone() {
            let file = matches!(self.code.route.kind, CodeRouteKind::Blob | CodeRouteKind::Blame);
            if !on_code || !file || self.code.route.selection.as_deref() != Some(selection.as_str()) {
                self.reveal = None;
            } else {
                match self.reveal_line(&selection, cx) {
                    Reveal::Done => self.reveal = None,
                    Reveal::Scrolled => again = true,
                    Reveal::NotLaidOut => again |= self.built_has("CodeBlock"),
                }
            }
        }
        // #EXP-2742: a PR link's row, once laid out, scrolled into view (a
        // later sync re-renders: no extra draws while it is not there yet).
        if self.reveal_pr {
            if self.binding.read(cx).state()["tab"].as_str() != Some("pulls") {
                self.reveal_pr = false;
            } else if let Some(done) = self.reveal_focused_pr(cx) {
                self.reveal_pr = !done;
                again |= !done;
            }
        }
        if again {
            self.settle_tries += 1;
            if self.settle_tries > 20 {
                self.reveal = None;
                self.focus_find = false;
            }
            cx.notify();
        } else {
            self.settle_tries = 0;
        }
    }

    /// #EXP-2742: scroll the focused PR's row to the middle of the outer
    /// scroller. `Some(true)` = it shows, `Some(false)` = scrolled (check
    /// again), `None` = not laid out yet.
    fn reveal_focused_pr(&self, cx: &mut gpui::Context<Self>) -> Option<bool> {
        let index = self.built.as_ref()?["pulls"].as_array()?.iter().position(|row| row["selected"].as_bool() == Some(true))?;
        let Some(outer) = self.outer.clone() else { return Some(true) };
        let view = self.view.read(cx);
        let id = format!("pr_{index}");
        let frame = view.placed_nodes().iter().find(|n| !n.removed && n.id == id).and_then(|n| view.frame(n.index)).filter(|frame| frame.h > 0.0)?;
        let viewport = outer.bounds();
        let height = f32::from(viewport.size.height);
        if height <= 0.0 {
            return None;
        }
        let scroll = -f32::from(outer.offset().y);
        let top = f32::from(view.origin().y) + frame.y - f32::from(viewport.origin.y) + scroll;
        if top >= scroll && top + frame.h <= scroll + height {
            return Some(true);
        }
        let next = (top - (height - frame.h) / 2.0).clamp(0.0, f32::from(outer.max_offset().y).max(0.0));
        if (next - scroll).abs() < 1.0 {
            return Some(true);
        }
        let offset = outer.offset();
        outer.set_offset(gpui::point(offset.x, gpui::px(-next)));
        Some(false)
    }

    /// The tree last built holds a `component` node.
    fn built_has(&self, component: &str) -> bool {
        fn has(node: &Value, component: &str) -> bool {
            match node {
                Value::Object(map) => map.get("component").and_then(Value::as_str) == Some(component) || map.values().any(|v| has(v, component)),
                Value::Array(list) => list.iter().any(|v| has(v, component)),
                _ => false,
            }
        }
        self.built.as_ref().is_some_and(|data| has(&data["codeTree"], component))
    }

    /// Scroll the outer scroller so the selection's first line shows (the
    /// web's anchor jump, CodeBlock's `ciRevealOffset` rule).
    fn reveal_line(&self, selection: &str, cx: &mut gpui::Context<Self>) -> Reveal {
        let (Some(outer), Some(start)) = (self.outer.clone(), super::repo_code::selection_start(selection)) else { return Reveal::Done };
        let view = self.view.read(cx);
        // Any laid-out line of the CodeBlock: the lines share one height.
        let Some((line, frame)) = view
            .placed_nodes()
            .iter()
            .filter(|n| !n.removed && n.owner_component.as_deref() == Some("CodeBlock") && n.part.as_deref() == Some("line"))
            .filter_map(|n| Some((n.props.get("line")?.as_u64()?, view.frame(n.index)?)))
            .find(|(_, frame)| frame.h > 0.0)
        else {
            return Reveal::NotLaidOut;
        };
        let viewport = outer.bounds();
        let height = f32::from(viewport.size.height);
        if height <= 0.0 {
            return Reveal::NotLaidOut;
        }
        let scroll = -f32::from(outer.offset().y);
        let top = f32::from(view.origin().y) + frame.y + (start as f32 - line as f32) * frame.h - f32::from(viewport.origin.y) + scroll;
        let next = super::repo_code::reveal_scroll(top, frame.h, scroll, height, f32::from(outer.max_offset().y));
        if next != scroll {
            let offset = outer.offset();
            outer.set_offset(gpui::point(offset.x, gpui::px(-next)));
            return Reveal::Scrolled;
        }
        // In view; else the scroller has not grown to the page yet.
        if top >= scroll && top + frame.h <= scroll + height { Reveal::Done } else { Reveal::Scrolled }
    }

    #[cfg(test)]
    pub(crate) fn for_shots(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        Self::new(crate::navigation::nav_for_window(window, cx), "r1".into(), window, cx)
    }

    /// The `repo-runs` / `repo-ci` specimens: `acme/engine` over
    /// repo-ci.json's runs, on `tab`.
    pub(crate) fn specimen(tab: &'static str, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let mut page = Self::new(crate::navigation::nav_for_window(window, cx), "r1".into(), window, cx);
        let case = &repo_ci::REPO_CI["runRows"][0];
        let mut runs = repo_ci::fixture_runs(&case["runs"]);
        for run in &mut runs {
            run.repository_id = Some("r1".into());
        }
        let mut jobs = repo_ci::fixture_jobs(&case["jobs"]);
        for (index, (job, check)) in jobs.iter_mut().zip(["test (linux)", "build", "lint", "build", "build", "build"]).enumerate() {
            job.id = format!("j{index}");
            job.check = check.into();
        }
        page.show(
            RepoPageShot {
                repo: json!({"id": "r1", "fullName": "acme/engine", "provider": "github", "defaultBranch": "main", "boards": []}),
                owner: true,
                tab,
                pulls: Vec::new(),
                branches: Some(vec![("main", "")]),
                settings: None,
                runs,
                jobs,
                ci: Some(json!({"config": {"requiredChecks": ["build"], "githubStatuses": true, "actionsRunners": false},
                    "secrets": [{"name": "NPM_TOKEN", "updatedAt": "2026-11-12T09:00:00.000Z"}, {"name": "SENTRY_AUTH_TOKEN", "updatedAt": "2026-11-13T08:15:00.000Z"}]})),
                now_ms: case["now"].as_str().and_then(domain::instant::parse_instant),
            },
            cx,
        );
        page
    }

    pub(crate) fn show(&mut self, shot: RepoPageShot, cx: &mut gpui::Context<Self>) {
        self.started = true;
        self.fetched.repo = Some(Ok(serde_json::from_value(shot.repo).expect("a repository row")));
        self.fetched.branches = shot.branches.map(|list| Ok(list.into_iter().map(|(name, sha)| RepoBranch { name: name.into(), sha: sha.into() }).collect()));
        self.fetched.settings = shot.settings.map(|settings| Ok(serde_json::from_value(settings).expect("repository settings")));
        self.adopt_sync(cx);
        self.fetched.ci = shot.ci.map(|ci| Ok(serde_json::from_value(ci).expect("CI settings")));
        self.adopt_ci(cx);
        let tab = shot.tab;
        self.binding.update(cx, |binding, cx| binding.update_state(|state| state["tab"] = json!(tab), cx));
        // A pinned clock: the Started / Updated relative times read off it.
        if let Some(now) = shot.now_ms {
            self.view.update(cx, |view, cx| view.set_clock(Some(now as f64), cx));
        }
        self.shot = Some(Pinned { owner: shot.owner, pulls: shot.pulls, runs: shot.runs, jobs: shot.jobs, now_ms: shot.now_ms });
        self.derived_prs.take();
        self.derived_ci.take();
        self.runs_built.take();
        cx.notify();
    }

    #[cfg(test)]
    fn count(&self, at: usize) {
        let mut counts = self.counts.get();
        counts[at] += 1;
        self.counts.set(counts);
    }

    fn pinned(&self) -> bool {
        self.shot.is_some()
    }

    fn owner(&self, cx: &App) -> bool {
        if let Some(pinned) = &self.shot {
            return pinned.owner;
        }
        settings_team_id(&self.nav, cx).is_some_and(|team| super::is_owner(cx, &team))
    }

    /// #EXP-1617: the repo's managers = its sharer or a team owner.
    fn manager(&self, cx: &App) -> bool {
        if self.owner(cx) {
            return true;
        }
        if self.pinned() {
            return false;
        }
        let me = queries::active_account(cx).map(|account| account.user_id);
        self.repo().and_then(|repo| repo.shared_by.as_ref()).is_some_and(|shared| me.as_deref() == Some(shared.id.as_str()))
    }

    fn pull_rows(&self, repository_id: &str, cx: &App) -> Vec<PullRequestRow> {
        if let Some(pinned) = &self.shot {
            return pinned.pulls.iter().filter(|pull| pull.repository_id.as_deref() == Some(repository_id)).cloned().collect();
        }
        Store::global(cx).collections().pull_requests.read(cx).iter().filter(|pull| pull.repository_id.as_deref() == Some(repository_id)).cloned().collect()
    }

    /// #EXP-1617: the repository's CI runs and jobs the page reads: a
    /// pinned page's all (its Runs tab draws from them), a synced page's
    /// newest run of each pipeline and its jobs (the pipelines' rows, the
    /// required checks' suggestions; its Runs tab reads the store).
    /// #EXP-2652: one pass over each table and nothing cloned that is not
    /// read (a scan of the runs per job took seconds on a big history).
    fn ci_rows(&self, repository_id: &str, cx: &App) -> (Vec<CiRunRow>, Vec<CiJobRow>) {
        if let Some(pinned) = &self.shot {
            let runs: Vec<CiRunRow> = pinned.runs.iter().filter(|run| run.repository_id.as_deref() == Some(repository_id)).cloned().collect();
            let ids: HashSet<&str> = runs.iter().map(|run| run.id.as_str()).collect();
            let jobs = pinned.jobs.iter().filter(|job| ids.contains(job.run_id.as_str())).cloned().collect();
            return (runs, jobs);
        }
        let Some(store) = Store::try_global(cx) else { return (Vec::new(), Vec::new()) };
        let collections = store.collections();
        // `pipeline_rows`' newest run per name, over references.
        let mut newest: HashMap<&str, &CiRunRow> = HashMap::new();
        let all_runs = collections.ci_runs.read(cx);
        for run in all_runs.iter().filter(|run| run.repository_id.as_deref() == Some(repository_id)) {
            match newest.get(run.name.as_str()) {
                Some(seen) if run.number.unwrap_or(0) <= seen.number.unwrap_or(0) => {}
                _ => {
                    newest.insert(run.name.as_str(), run);
                }
            }
        }
        let runs: Vec<CiRunRow> = newest.into_values().cloned().collect();
        // #EXP-2658: their jobs by the run index, not a scan of every job.
        let all_jobs = collections.ci_jobs.read(cx);
        let jobs = runs.iter().flat_map(|run| all_jobs.in_group(&run.id)).cloned().collect();
        (runs, jobs)
    }

    /// #EXP-2652: a synced table's revision (a pinned page: 0, its rows
    /// change only with [`Self::show`]).
    fn revision<T: 'static>(&self, collection: impl Fn(&sync::Collections) -> &Entity<sync::Collection<T>>, cx: &App) -> u64 {
        match (&self.shot, Store::try_global(cx)) {
            (None, Some(store)) => collection(store.collections()).read(cx).revision(),
            _ => 0,
        }
    }

    /// #EXP-2652: the PR tree and the branches of `repo`, derived once per
    /// change of what they read ([`PrKey`]): a CI row's write keeps them.
    fn pr_rows(&self, repo: &RepoRow, default_branch: &str, cx: &App) -> Rc<PrRows> {
        let key = PrKey {
            repo: repo.id.clone(),
            revision: self.revision(|c| &c.pull_requests, cx),
            branches: self.fetched.branches.clone(),
            default_branch: default_branch.to_string(),
            focus: self.focus_pr,
        };
        if let Some((_, rows)) = self.derived_prs.borrow().as_ref().filter(|(at, _)| *at == key) {
            return rows.clone();
        }
        let _span = tracing::trace_span!("repo_page.prs").entered();
        #[cfg(test)]
        self.count(1);
        let pull_rows = self.pull_rows(&repo.id, cx);
        let by_id: HashMap<&str, &PullRequestRow> = pull_rows.iter().map(|pull| (pull.id.as_str(), pull)).collect();
        let prs: Vec<RepoPr> = pull_rows.iter().map(RepoPr::from_row).collect();
        let (tree, focus) = repo_pr_focus(&prs, self.focus_pr);
        let pulls: Vec<Value> = tree
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let pill = by_id.get(row.id.as_str()).map(|pull| domain::repo_page::merge_pill(pull));
                let (label, glyph) = pill.map_or((String::new(), ""), |p| (p.label, p.glyph.id()));
                json!({"key": row.id, "identifier": row.identifier, "title": row.title, "subtitle": row.subtitle, "depth": row.depth, "checks": row.checks, "pill": label, "pillGlyph": glyph, "selected": focus == Some(index)})
            })
            .collect();
        let branches = match &self.fetched.branches {
            None => Value::Null,
            Some(Err(_)) => json!([]),
            Some(Ok(list)) => repo_branches(list, default_branch, &prs)
                .into_iter()
                .map(|row| json!({"name": row.name, "sha": row.sha, "isDefault": row.is_default, "pr": row.pr_number.map(|n| format!("#{n}"))}))
                .collect(),
        };
        let mut names: Vec<String> = match &self.fetched.branches {
            Some(Ok(list)) => list.iter().map(|branch| branch.name.clone()).collect(),
            _ => Vec::new(),
        };
        if !names.iter().any(|name| name == default_branch) {
            names.insert(0, default_branch.to_string());
        }
        let rows = Rc::new(PrRows { pulls, branches, names });
        *self.derived_prs.borrow_mut() = Some((key, rows.clone()));
        rows
    }

    /// #EXP-2652: the pipelines and the required checks' suggestions of
    /// `repo`, derived once per change of what they read ([`CiKey`]).
    fn ci_derived(&self, repo: &RepoRow, cx: &App) -> Rc<CiRows> {
        let required = match &self.fetched.ci {
            Some(Ok(ci)) => Some((ci.config.required_checks.clone().unwrap_or_default(), ci.checks.clone())),
            _ => None,
        };
        let key = CiKey { repo: repo.id.clone(), revisions: [self.revision(|c| &c.ci_runs, cx), self.revision(|c| &c.ci_jobs, cx)], required };
        if let Some((_, rows)) = self.derived_ci.borrow().as_ref().filter(|(at, _)| *at == key) {
            return rows.clone();
        }
        let _span = tracing::trace_span!("repo_page.ci").entered();
        #[cfg(test)]
        self.count(3);
        let (runs, jobs) = self.ci_rows(&repo.id, cx);
        let pipelines: Vec<Value> = repo_ci::pipeline_rows(&runs).into_iter().map(|row| json!({"name": row.name, "state": row.state})).collect();
        // #EXP-2724: from `ci.repoSettings` → `checks`, not the synced jobs.
        let suggestions = key
            .required
            .as_ref()
            .map(|(required, checks)| repo_ci::check_suggestions(checks, required).into_iter().map(|name| json!({"label": name, "value": name})).collect());
        let rows = Rc::new(CiRows { pipelines, suggestions, runs, jobs });
        *self.derived_ci.borrow_mut() = Some((key, rows.clone()));
        rows
    }

    /// #EXP-2652: the Runs tab's tree, built once per change of what it
    /// reads (every synced table the CI page reads, the inner tab, the
    /// clock's second: a running row's duration).
    fn runs_tree(&self, repo: &RepoRow, rows: &CiRows, filter: domain::ci_page::CiRunsFilter, cx: &App) -> Rc<Value> {
        let revisions = if self.pinned() { Vec::new() } else { crate::ci_page::synced_revisions(cx) };
        let key = RunsKey { repo: repo.id.clone(), revisions, filter, second: self.now_ms() / 1000 };
        if let Some((_, tree)) = self.runs_built.borrow().as_ref().filter(|(at, _)| *at == key) {
            return tree.clone();
        }
        let _span = tracing::trace_span!("repo_page.runs").entered();
        #[cfg(test)]
        self.count(2);
        let state = crate::ci_page::RunsState { filter: key.filter.clone(), phone: false, repository_id: Some(repo.id.clone()) };
        // The list's own filter: its one repository.
        let filter = domain::ci_page::CiRunsFilter { repository_id: Some(repo.id.clone()), ..key.filter.clone() };
        let tree = Rc::new(crate::ci_page::runs_tree(&self.ci_input(repo, &rows.runs, &rows.jobs, &filter, cx), &state));
        *self.runs_built.borrow_mut() = Some((key, tree.clone()));
        tree
    }

    /// #EXP-2169: the CI page's data for the Runs tab (web `RepoRunsTab`):
    /// the synced rows (a pinned page: its own runs and jobs), `repos` =
    /// this repository alone.
    fn ci_input(&self, repo: &RepoRow, runs: &[CiRunRow], jobs: &[CiJobRow], filter: &domain::ci_page::CiRunsFilter, cx: &App) -> domain::ci_page::CiPageInput {
        let own = domain::ci_page::CiPageRepo { id: repo.id.clone(), full_name: repo.full_name.clone(), default_branch: None };
        if !self.pinned() {
            // #EXP-2214: the synced repositories (the default branch decides
            // a release run), this one at least.
            let mut repos = crate::ci_page::page_repos(cx);
            if !repos.iter().any(|known| known.id == repo.id) {
                repos.push(own.clone());
            }
            if let Some(input) = crate::ci_page::runs_input(repos.clone(), Some(&repo.id), filter, cx) {
                return input;
            }
        }
        let repos = vec![own];
        let now_ms = self.now_ms();
        let now = chrono::DateTime::from_timestamp_millis(now_ms).unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        domain::ci_page::CiPageInput {
            runs: runs.iter().map(crate::ci_page::page_run).collect(),
            jobs: jobs.iter().map(crate::ci_page::page_job).collect(),
            repos,
            now,
            ..Default::default()
        }
    }

    fn now_ms(&self) -> i64 {
        self.shot.as_ref().and_then(|pinned| pinned.now_ms).unwrap_or_else(crate::session_data::now_ms)
    }

    /// The loaded CI config into the bound controls (required checks, the
    /// switches).
    fn adopt_ci(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(Ok(ci)) = &self.fetched.ci else { return };
        let config = ci.config.clone();
        self.binding.update(cx, |binding, cx| binding.update_state(|state| {
            state["required"] = json!(config.required_checks.clone().unwrap_or_default());
            state["githubStatuses"] = json!(config.github_statuses.unwrap_or(false));
            state["actionsRunners"] = json!(config.actions_runners.unwrap_or(false));
            state["pullRequestSecrets"] = json!(config.pull_request_secrets.unwrap_or(false));
        }, cx));
    }

    /// #EXP-2176: the loaded sync into the bound controls (the mode, the URL
    /// draft, the token row, the options); the token is never read back.
    fn adopt_sync(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(sync) = self.sync().cloned() else { return };
        let empty = self.repo_empty();
        self.binding.update(cx, |binding, cx| binding.update_state(|state| {
            let url = sync.url.clone().unwrap_or_default();
            state["syncMode"] = json!(sync.mode);
            state["syncUrl"] = json!(url);
            state["syncToken"] = json!("");
            sync_draft(state, &sync.mode, empty, &url);
        }, cx));
    }

    fn sync(&self) -> Option<&api::repositories::RepoSync> {
        self.fetched.settings.as_ref().and_then(|settings| settings.as_ref().ok()).map(|settings| &settings.sync)
    }

    /// No branch yet (web: the branch list is empty): Import once is offered.
    fn repo_empty(&self) -> bool {
        !matches!(&self.fetched.branches, Some(Ok(list)) if !list.is_empty())
    }

    /// #EXP-2176: one `repositories.setSync` (owners); `token` = a new one.
    fn save_sync(&mut self, mode: String, url: String, token: Option<String>, cx: &mut gpui::Context<Self>) {
        let Some(repo) = self.repo().cloned() else { return };
        self.write("save", "the sync", cx, move |trpc| {
            api::repositories::set_sync(trpc, &repo.id, &mode, (!url.is_empty()).then_some(url.as_str()), token.as_deref()).map(|_| ())
        });
    }

    fn repo(&self) -> Option<&RepoRow> {
        self.fetched.repo.as_ref().and_then(|repo| repo.as_ref().ok())
    }

    /// The first load. #EXP-2242: the synced row shows the page at once and
    /// its sections load beside `repositories.list`, which then replaces the
    /// row (the healed default branch, the sharer). No synced row (the shape
    /// has not caught up, a by-name drive) = the list resolves it first.
    fn ensure_loaded(&mut self, cx: &mut gpui::Context<Self>) {
        if self.started || self.pinned() {
            return;
        }
        let (Some(team_id), Some(trpc)) = (settings_team_id(&self.nav, cx), queries::trpc_client(cx)) else { return };
        self.started = true;
        let key = self.key.clone();
        // #EXP-2171 (repo-page.json): a slug resolves ONLY against the synced
        // rows' `slug`, never the name's last segment.
        let slug_id = Store::try_global(cx).and_then(|store| store.collections().repositories.read(cx).iter().find(|row| row.team_id == team_id && row.slug.as_deref() == Some(key.as_str())).map(|row| row.id.clone()));
        // #EXP-2171: the synced row answers while the list is out of reach.
        let synced: Option<RepoRow> = Store::try_global(cx)
            .and_then(|store| store.collections().repositories.read(cx).iter().find(|row| row.id == key || slug_id.as_deref() == Some(row.id.as_str())).cloned())
            .and_then(|row| {
                let shared = row.shared_by_user_id.clone().map(|id| json!({"id": id}));
                serde_json::from_value(json!({"id": row.id, "fullName": row.full_name, "provider": row.provider, "defaultBranch": row.effective_default_branch(), "private": row.private.unwrap_or(false), "inaccessibleAt": row.inaccessible_at, "sharedBy": shared})).ok()
            });
        if let Some(row) = synced.clone() {
            self.fetched.repo = Some(Ok(row.clone()));
            self.load_sections(row, cx);
        }
        cx.spawn(async move |this, cx| {
            let repo = cx
                .background_executor()
                .spawn(async move {
                    let listed = fetch_repositories(&trpc, &team_id).map_err(|err| err.user_message());
                    let listed = match (listed, synced) {
                        (Err(_), Some(row)) => Ok(vec![row]),
                        (listed, _) => listed,
                    };
                    listed.and_then(|rows| {
                        rows.into_iter()
                            .find(|row| match key.strip_prefix(BY_NAME) {
                                Some(name) => row.full_name.ends_with(&format!("/{name}")),
                                None => row.id == key || slug_id.as_deref() == Some(row.id.as_str()),
                            })
                            .ok_or_else(|| "This repository is gone.".to_string())
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // The sections of the synced row are this repository's: only
                // a repository the list resolved first loads them now.
                let shown = this.repo().map(|repo| repo.id.clone());
                this.fetched.repo = Some(repo.clone());
                if let Ok(repo) = repo {
                    if shown.as_deref() != Some(repo.id.as_str()) {
                        this.load_sections(repo, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The first load's server reads of `repo`, side by side: its branches
    /// with an eCode repo's settings (the sync draft needs both), and its CI
    /// settings.
    fn load_sections(&mut self, repo: RepoRow, cx: &mut gpui::Context<Self>) {
        #[cfg(test)]
        if let Some(branches) = BENCH_BRANCHES.with(|branches| branches.borrow().clone()) {
            self.fetched.branches = Some(Ok(branches));
            self.fetched.ci = Some(Ok(api::ci::RepoCiSettings::default()));
            return;
        }
        let Some(trpc) = queries::trpc_client(cx).map(std::sync::Arc::new) else { return };
        let ecode = repo.provider() == "ecode";
        let branches = cx.background_executor().spawn({
            let (trpc, repo) = (trpc.clone(), repo.clone());
            async move { load_branches(&trpc, &repo) }
        });
        let settings = ecode.then(|| {
            cx.background_executor().spawn({
                let (trpc, id) = (trpc.clone(), repo.id.clone());
                async move { api::repositories::settings(&trpc, &id).map_err(|err| err.user_message()) }
            })
        });
        cx.spawn(async move |this, cx| {
            let branches = branches.await;
            let settings = match settings {
                Some(settings) => Some(settings.await),
                None => None,
            };
            let _ = this.update(cx, |this, cx| {
                this.fetched.branches = Some(branches);
                this.fetched.settings = settings;
                this.adopt_sync(cx);
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let ci = cx.background_executor().spawn(async move { api::ci::repo_settings(&trpc, &repo.id).map_err(|err| err.user_message()) }).await;
            let _ = this.update(cx, |this, cx| {
                this.fetched.ci = Some(ci);
                this.adopt_ci(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// #EXP-2171: a sidebar menu's tab for this repository, taken once.
    /// #EXP-2742: a link's PR (highlighted), branch (Code on it) or commit
    /// (Commits from it).
    fn take_tab_request(&mut self, cx: &mut gpui::Context<Self>) {
        let Some((id, focus)) = cx.try_global::<RepoTabRequest>().and_then(|request| request.0.clone()) else { return };
        if id != self.key && self.repo().is_none_or(|repo| repo.id != id) {
            return;
        }
        cx.set_global(RepoTabRequest(None));
        self.focus_pr = None;
        let tab = match focus {
            RepoFocus::Tab(None) => {
                cx.notify();
                return;
            }
            RepoFocus::Tab(Some(tab)) => domain::repo_page::repo_tab(Some(&tab), None),
            RepoFocus::Pull(number) => {
                self.focus_pr = Some(number);
                self.reveal_pr = true;
                self.derived_prs.take();
                "pulls"
            }
            RepoFocus::Branch(r#ref) => {
                self.code.route = domain::code_view::CodeRoute { kind: domain::code_view::CodeRouteKind::Tree, r#ref, path: String::new(), selection: None, plain: false };
                "code"
            }
            RepoFocus::Commit(sha) => {
                self.code.commits_ref = sha;
                self.code.commits_path = String::new();
                "commits"
            }
        };
        self.tab_explicit = true;
        self.binding.update(cx, |binding, cx| binding.update_state(|state| state["tab"] = json!(tab), cx));
    }

    /// #EXP-2242: the kept page is shown again ([`RepoScreen`]): its server
    /// reads run again behind what it shows. A failed one keeps what is
    /// there; the sync draft follows only a sync that changed on the server.
    fn revisit(&mut self, cx: &mut gpui::Context<Self>) {
        if self.pinned() {
            return;
        }
        // The bench has no server: its answers would land inside the switch
        // they follow (a real one lands a round trip later).
        #[cfg(test)]
        if BENCH_BRANCHES.with(|branches| branches.borrow().is_some()) {
            return;
        }
        let (Some(repo), Some(team_id), Some(trpc)) = (self.repo().cloned(), settings_team_id(&self.nav, cx), queries::trpc_client(cx).map(std::sync::Arc::new)) else { return };
        let listed = cx.background_executor().spawn({
            let (trpc, id) = (trpc.clone(), repo.id.clone());
            async move { fetch_repositories(&trpc, &team_id).ok().map(|rows| rows.into_iter().find(|row| row.id == id).ok_or_else(|| "This repository is gone.".to_string())) }
        });
        let sections = cx.background_executor().spawn(async move {
            let settings = (repo.provider() == "ecode").then(|| api::repositories::settings(&trpc, &repo.id).map_err(|err| err.user_message()));
            let ci = api::ci::repo_settings(&trpc, &repo.id).map_err(|err| err.user_message());
            (load_branches(&trpc, &repo), settings, ci)
        });
        cx.spawn(async move |this, cx| {
            let (branches, settings, ci) = sections.await;
            let _ = this.update(cx, |this, cx| {
                if branches.is_ok() {
                    this.fetched.branches = Some(branches);
                }
                if let Some(Ok(settings)) = settings {
                    let sync = |sync: &api::repositories::RepoSync| (sync.mode.clone(), sync.url.clone());
                    let changed = this.sync().map(sync) != Some(sync(&settings.sync));
                    this.fetched.settings = Some(Ok(settings));
                    if changed {
                        this.adopt_sync(cx);
                    }
                }
                if ci.is_ok() {
                    this.fetched.ci = Some(ci);
                    this.adopt_ci(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let Some(repo) = listed.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.fetched.repo = Some(repo);
                cx.notify();
            });
        })
        .detach();
    }

    /// Re-read the branches and settings after a write.
    fn reload(&mut self, cx: &mut gpui::Context<Self>) {
        let (Some(repo), Some(trpc)) = (self.repo().cloned(), queries::trpc_client(cx)) else { return };
        cx.spawn(async move |this, cx| {
            let (branches, settings, ci) = cx
                .background_executor()
                .spawn(async move {
                    let settings = (repo.provider() == "ecode").then(|| api::repositories::settings(&trpc, &repo.id).map_err(|err| err.user_message()));
                    let ci = api::ci::repo_settings(&trpc, &repo.id).map_err(|err| err.user_message());
                    (load_branches(&trpc, &repo), settings, ci)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.fetched.branches = Some(branches);
                if settings.is_some() {
                    this.fetched.settings = settings;
                    this.adopt_sync(cx);
                }
                // A failed re-read keeps what the page shows.
                if ci.is_ok() || this.fetched.ci.is_none() {
                    this.fetched.ci = Some(ci);
                    this.adopt_ci(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn action(&mut self, name: &str, key: &str, payload: &Value, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let value = payload.get("value").and_then(Value::as_str).map(str::to_string);
        match name {
            "retry" => {
                self.started = false;
                self.fetched = Fetched::default();
                cx.notify();
            }
            "tab" => {
                self.tab_explicit = true;
                let tab = domain::repo_page::repo_tab(value.as_deref(), self.code.refs().as_ref().and_then(|refs| domain::code_view::code_has_commits(Some(refs))));
                self.binding.update(cx, |binding, cx| binding.update_state(|state| state["tab"] = json!(tab), cx));
            }
            "pr" => {
                let url = self.repo().map(|repo| self.pull_rows(&repo.id, cx)).unwrap_or_default().into_iter().find(|pull| pull.id == key).and_then(|pull| pull.url);
                if let Some(url) = url {
                    super::open_url(cx, url);
                }
            }
            "copy" => {
                if let Some(url) = self.clone_url() {
                    cx.write_to_clipboard(ClipboardItem::new_string(url));
                }
            }
            "branch" => {
                let (Some(repo), Some(branch)) = (self.repo().cloned(), value) else { return };
                if branch == repo.default_branch {
                    return;
                }
                self.write("set", "the default branch", cx, move |trpc| api::repositories::set_default_branch(trpc, &repo.id, Some(&branch)));
            }
            "restore" => {
                let backup = key.to_string();
                self.binding.update(cx, |binding, cx| binding.update_state(|state| {
                    state["restoreOpen"] = json!(true);
                    state["restoreId"] = json!(backup);
                }, cx));
            }
            "restore_cancel" => self.binding.update(cx, |binding, cx| binding.update_state(|state| state["restoreOpen"] = json!(false), cx)),
            // #EXP-2171: Remove (its managers) behind prompts.json
            // `remove-repository`; the boards defaulting to it keep none.
            "remove" => self.binding.update(cx, |binding, cx| binding.update_state(|state| state["removeOpen"] = json!(true), cx)),
            "remove_cancel" => self.binding.update(cx, |binding, cx| binding.update_state(|state| state["removeOpen"] = json!(false), cx)),
            "remove_confirm" => {
                self.binding.update(cx, |binding, cx| binding.update_state(|state| state["removeOpen"] = json!(false), cx));
                let (Some(repo), Some(trpc)) = (self.repo().cloned(), queries::trpc_client(cx)) else { return };
                let handle = window.window_handle();
                let screen = self.screen;
                cx.spawn(async move |_, cx| {
                    let id = repo.id.clone();
                    let result = cx.background_executor().spawn(async move { api::repositories::remove(&trpc, &id) }).await;
                    let _ = handle.update(cx, |_, window, cx| match result {
                        Ok(_) if screen => crate::navigation::navigate(window, cx, crate::navigation::Screen::Home),
                        Ok(_) => crate::sidebar::select_settings_section(window, cx, SettingsSection::Repositories),
                        Err(err) => crate::action_error::failed_action_err("remove", &repo.full_name, &err, cx),
                    });
                })
                .detach();
            }
            "restore_confirm" => {
                let backup = self.binding.read(cx).state()["restoreId"].as_str().unwrap_or_default().to_string();
                self.binding.update(cx, |binding, cx| binding.update_state(|state| state["restoreOpen"] = json!(false), cx));
                let Some(repo) = self.repo().cloned() else { return };
                if backup.is_empty() {
                    return;
                }
                self.write("restore", "the backup", cx, move |trpc| api::repositories::restore(trpc, &repo.id, &backup));
            }
            // #EXP-2176 SYNC: a mode other than Off needs a URL.
            "sync_mode" => {
                let Some(sync) = self.sync().cloned() else { return };
                let Some(mode) = value.filter(|mode| ["none", "mirror", "import"].contains(&mode.as_str())) else { return };
                let url = self.binding.read(cx).state()["syncUrl"].as_str().unwrap_or_default().trim().to_string();
                if mode == sync.mode || (mode != "none" && url.is_empty()) {
                    return;
                }
                let empty = self.repo_empty();
                let bound = mode.clone();
                self.binding.update(cx, |binding, cx| binding.update_state(|state| {
                    state["syncMode"] = json!(bound);
                    sync_draft(state, &bound, empty, &url);
                }, cx));
                self.save_sync(mode, url, None, cx);
            }
            "sync_url_edit" | "sync_url_save" => {
                let empty = self.repo_empty();
                if let Some(url) = value {
                    self.binding.update(cx, |binding, cx| binding.update_state(|state| {
                        let mode = state["syncMode"].as_str().unwrap_or("none").to_string();
                        state["syncUrl"] = json!(url);
                        sync_draft(state, &mode, empty, &url);
                    }, cx));
                }
                if name == "sync_url_edit" {
                    return;
                }
                // Saved on blur or enter; an empty URL turns the sync off.
                let Some(sync) = self.sync().cloned() else { return };
                let url = self.binding.read(cx).state()["syncUrl"].as_str().unwrap_or_default().trim().to_string();
                if url == sync.url.clone().unwrap_or_default() {
                    return;
                }
                let mode = if url.is_empty() { "none".to_string() } else { sync.mode.clone() };
                self.save_sync(mode, url, None, cx);
            }
            "sync_token_edit" => {
                let token = value.unwrap_or_default();
                self.binding.update(cx, |binding, cx| binding.update_state(|state| state["syncToken"] = json!(token), cx));
            }
            // Saved on blur; empty keeps the stored one.
            "sync_token_save" => {
                let Some(sync) = self.sync().cloned() else { return };
                let state = self.binding.read(cx).state();
                let token = value.unwrap_or_else(|| state["syncToken"].as_str().unwrap_or_default().to_string()).trim().to_string();
                let url = state["syncUrl"].as_str().unwrap_or_default().trim().to_string();
                if token.is_empty() {
                    return;
                }
                self.binding.update(cx, |binding, cx| binding.update_state(|state| state["syncToken"] = json!(""), cx));
                self.save_sync(sync.mode, url, Some(token), cx);
            }
            _ => self.ci_action(name, key, payload, window, cx),
        }
    }

    /// #EXP-2665: the Runs tab's pickers (web `RepoRunsTab`) move the
    /// bound filter.
    fn ci_event(&mut self, event: &eui_gpui::host::ActionEvent, cx: &mut gpui::Context<Self>) {
        let mut state = crate::ci_page::RunsState { filter: self.runs_filter(cx), ..Default::default() };
        if state.pick(event) {
            let filter = json!(state.filter);
            self.binding.update(cx, |binding, cx| binding.update_state(|state| state["runsFilter"] = filter.clone(), cx));
        }
    }

    /// #EXP-2665: the Runs tab's filter as bound.
    fn runs_filter(&self, cx: &App) -> domain::ci_page::CiRunsFilter {
        serde_json::from_value(self.binding.read(cx).state()["runsFilter"].clone()).unwrap_or_default()
    }

    /// #EXP-1617: the Runs tab and the CI section's events.
    fn ci_action(&mut self, name: &str, key: &str, payload: &Value, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let value = payload.get("value").and_then(Value::as_str).map(str::to_string);
        let set = |page: &mut Self, cx: &mut gpui::Context<Self>, apply: &dyn Fn(&mut Value)| page.binding.update(cx, |binding, cx| binding.update_state(|state| apply(state), cx));
        match name {
            // A run row (the CI page's): the run page.
            crate::ci_page::EVENT_OPEN_RUN => {
                let run_id = key.to_string();
                if !run_id.is_empty() && !self.pinned() {
                    crate::navigation::navigate(window, cx, crate::navigation::Screen::CiRun { run_id, job: None });
                }
            }
            "required" => {
                let Some(values) = payload.get("values").and_then(Value::as_array) else { return };
                let mut checks: Vec<String> = Vec::new();
                for entry in values.iter().filter_map(Value::as_str).map(str::trim).filter(|entry| !entry.is_empty()) {
                    if !checks.iter().any(|check| check == entry) {
                        checks.push(entry.to_string());
                    }
                }
                let bound = json!(checks.clone());
                set(self, cx, &|state| state["required"] = bound.clone());
                let Some(repo) = self.repo().cloned() else { return };
                let input = api::ci::RepoCiConfigInput { repository_id: repo.id, required_checks: Some(checks), ..Default::default() };
                self.write("save", "the required checks", cx, move |trpc| api::ci::set_repo_config(trpc, &input));
            }
            "ci_switch" => {
                let checked = payload.get("checked").and_then(Value::as_bool).unwrap_or(false);
                let field = key.to_string();
                let Some(repo) = self.repo().cloned() else { return };
                let mut input = api::ci::RepoCiConfigInput { repository_id: repo.id, ..Default::default() };
                match field.as_str() {
                    "githubStatuses" => input.github_statuses = Some(checked),
                    "actionsRunners" => input.actions_runners = Some(checked),
                    // #EXP-2861: only an owner turns it on, in the web app; here it only goes off.
                    "pullRequestSecrets" if !checked => input.pull_request_secrets = Some(false),
                    _ => return,
                }
                set(self, cx, &|state| state[field.as_str()] = json!(checked));
                self.write("save", "the CI setting", cx, move |trpc| api::ci::set_repo_config(trpc, &input));
            }
            "secret_add" => set(self, cx, &|state| {
                state["secretOpen"] = json!(true);
                state["secretName"] = json!("");
                state["secretValue"] = json!("");
                state["secretInvalid"] = json!(false);
            }),
            "secret_edit" => {
                let text = value.unwrap_or_default();
                let field = if key == "value" { "secretValue" } else { "secretName" };
                set(self, cx, &|state| {
                    state[field] = json!(text);
                    if field == "secretName" {
                        state["secretInvalid"] = json!(false);
                    }
                });
            }
            "secret_cancel" => set(self, cx, &|state| state["secretOpen"] = json!(false)),
            "secret_dialog" => {
                if payload.get("open").and_then(Value::as_bool) == Some(false) {
                    set(self, cx, &|state| state["secretOpen"] = json!(false));
                }
            }
            "secret_save" => {
                let state = self.binding.read(cx).state();
                let (name, secret) = (state["secretName"].as_str().unwrap_or_default().trim().to_string(), state["secretValue"].as_str().unwrap_or_default().to_string());
                if !repo_ci::secret_name(&name) {
                    set(self, cx, &|state| state["secretInvalid"] = json!(true));
                    return;
                }
                if secret.is_empty() {
                    return;
                }
                set(self, cx, &|state| {
                    state["secretOpen"] = json!(false);
                    state["secretValue"] = json!("");
                });
                let Some(repo) = self.repo().cloned() else { return };
                self.write("save", "the secret", cx, move |trpc| api::ci::set_secret(trpc, &repo.id, &name, &secret));
            }
            "secret_delete" => {
                let secret = key.to_string();
                set(self, cx, &|state| {
                    state["deleteOpen"] = json!(true);
                    state["deleteName"] = json!(secret.clone());
                });
            }
            "delete_cancel" => set(self, cx, &|state| state["deleteOpen"] = json!(false)),
            "delete_confirm" => {
                let secret = self.binding.read(cx).state()["deleteName"].as_str().unwrap_or_default().to_string();
                set(self, cx, &|state| state["deleteOpen"] = json!(false));
                let Some(repo) = self.repo().cloned() else { return };
                if secret.is_empty() {
                    return;
                }
                self.write("delete", "the secret", cx, move |trpc| api::ci::delete_secret(trpc, &repo.id, &secret));
            }
            _ => {}
        }
    }

    /// One owner write off the executor: a toast on failure, a reload after.
    fn write(&mut self, verb: &'static str, thing: &'static str, cx: &mut gpui::Context<Self>, run: impl FnOnce(&api::TrpcClient) -> Result<(), api::ApiError> + Send + 'static) {
        let Some(trpc) = queries::trpc_client(cx) else { return };
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { run(&trpc) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(err) = &result {
                    crate::action_error::failed_action_err(verb, thing, err, cx);
                    // The document anew: a picker goes back to the kept value.
                    this.built = None;
                    this.built_from = None;
                    cx.notify();
                }
                this.reload(cx);
            });
        })
        .detach();
    }

    /// `exp://<team>/<name>` (the server's remote URL when it sent one).
    fn clone_url(&self) -> Option<String> {
        let repo = self.repo()?;
        (repo.provider() == "ecode").then(|| {
            self.fetched
                .settings
                .as_ref()
                .and_then(|settings| settings.as_ref().ok())
                .and_then(|settings| settings.remote_url.clone())
                .filter(|url| !url.is_empty())
                .unwrap_or_else(|| format!("exp://{}", repo.full_name))
        })
    }

    /// #EXP-2227: the Code tab's repo (its full name and clone URL).
    fn code_repo(&self, repo: &RepoRow) -> domain::code_view::CodeViewRepo {
        let clone_url = self.clone_url().unwrap_or_else(|| domain::sidebar_tree::repository_clone_url(repo.provider(), &repo.full_name));
        domain::code_view::CodeViewRepo { full_name: repo.full_name.clone(), clone_url }
    }

    /// #EXP-2227: the Code screen (`code_view_screen`, with its `tabs`) and
    /// the Commits tree of the tab shown (`Null` for the others).
    fn code_trees(&self, repo: &RepoRow, tab: &str, _cx: &App) -> (Value, Value) {
        let _span = tracing::trace_span!("repo_page.code").entered();
        match tab {
            "code" => {
                // The blame ages read a minute-stable clock (no rebuild per frame).
                let now_ms = self.now_ms() / 60_000 * 60_000;
                let now = chrono::DateTime::from_timestamp_millis(now_ms).unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                let screen = domain::code_view::code_view_screen(&self.code.input(self.code_repo(repo), &repo.default_branch, &now));
                (json!({"tree": screen.tree, "tabs": screen.tabs, "title": screen.title}), Value::Null)
            }
            "commits" => {
                let offset = i64::from(chrono::Local::now().offset().local_minus_utc() / 60);
                (Value::Null, domain::code_view::code_commits_tree(&self.code.commits_input(self.code_repo(repo), &repo.default_branch, offset)))
            }
            _ => (Value::Null, Value::Null),
        }
    }

    /// #EXP-2227: start the reads the Code / Commits tab needs now.
    fn ensure_code(&mut self, cx: &mut gpui::Context<Self>) {
        if self.pinned() {
            return;
        }
        let Some(repo) = self.repo().cloned() else { return };
        let tab = self.binding.read(cx).state()["tab"].as_str().unwrap_or_default().to_string();
        // An empty repository opens on Pull requests unless a tab was asked for.
        if tab == "code" && !self.tab_explicit && domain::code_view::code_has_commits(self.code.refs().as_ref()) == Some(false) {
            self.binding.update(cx, |binding, cx| binding.update_state(|state| state["tab"] = json!("pulls"), cx));
            return;
        }
        #[cfg(test)]
        if BENCH_CODE.with(std::cell::Cell::get) && tab == "code" {
            self.code.load_fixture_world_of(&repo.id, &repo.default_branch);
        }
        let reads = self.code.reads(&repo.id, &repo.default_branch, &tab);
        let missing = self.code.take_missing(reads);
        if missing.is_empty() {
            return;
        }
        for read in missing {
            let Some(trpc) = queries::trpc_client(cx) else {
                // Signed out: forget the marks, a later render retries.
                self.code.forget(&read.key);
                continue;
            };
            cx.spawn(async move |this, cx| {
                let origin = trpc.base_url().to_string();
                let (key, procedure, input) = (read.key, read.procedure, read.input);
                let result = cx.background_executor().spawn(async move { api::repositories::code_read(&trpc, procedure, &input) }).await;
                let _ = this.update(cx, |this, cx| {
                    if let Err(err) = &result {
                        crate::action_error::failed_action_err("load", "the code", err, cx);
                    }
                    this.code.answer(key, result.map_err(|err| err.user_message()), &origin);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// #EXP-2227: one Code / Commits tree event (code-view.json Events).
    fn code_event(&mut self, event: &eui_gpui::host::ActionEvent, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(repo) = self.repo().cloned() else { return };
        let tab = self.binding.read(cx).state()["tab"].as_str().unwrap_or_default().to_string();
        let mut context = event.context.clone();
        if let Some(map) = context.as_object_mut() {
            map.insert("event".into(), json!(event.event));
            // A press carries its value in the context, a pick in the
            // payload: the payload's `value` / `anchor` win (web `onAction`).
            if let Some(Value::Object(payload)) = &event.payload {
                for (key, value) in payload {
                    if matches!(key.as_str(), "value" | "anchor") && value.is_string() {
                        map.insert(key.clone(), value.clone());
                    } else {
                        map.entry(key.clone()).or_insert_with(|| value.clone());
                    }
                }
            }
        }
        let clone_url = self.code_repo(&repo).clone_url;
        let before = self.code.route.clone();
        let effect = self.code.on_event(&event.name, &context, &tab, &repo.default_branch, &clone_url);
        // The view moved (a pick, a row, a ref): the field that fired it goes
        // away, so the page takes the keys back (`t`, `y`, `b`, Esc).
        if self.code.route != before {
            window.focus(&self.focus, cx);
            // #EXP-2235: Go to file opened (its button, the left pane's field).
            self.focus_find |= self.code.route.kind == domain::code_view::CodeRouteKind::Find && before.kind != domain::code_view::CodeRouteKind::Find;
        }
        self.run_code_effect(effect, &repo, window, cx);
        cx.notify();
    }

    fn run_code_effect(&mut self, effect: super::repo_code::CodeEffect, repo: &RepoRow, window: &mut Window, cx: &mut gpui::Context<Self>) {
        use super::repo_code::CodeEffect;
        match effect {
            CodeEffect::None => {}
            CodeEffect::Tab(tab) => {
                self.tab_explicit = true;
                self.binding.update(cx, |binding, cx| binding.update_state(|state| state["tab"] = json!(tab), cx));
            }
            CodeEffect::Copy(text, toast) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                crate::toast::success(domain::code_view::copy(toast), window, cx);
            }
            CodeEffect::Open(url) => {
                if !self.pinned() {
                    super::open_url(cx, url);
                }
            }
            CodeEffect::CopyLink => {
                if let Some(url) = self.code_link(repo, cx) {
                    cx.write_to_clipboard(ClipboardItem::new_string(url));
                    crate::toast::success(domain::code_view::copy("copiedLink"), window, cx);
                }
            }
            CodeEffect::More => {
                let (Some(read), Some(trpc)) = (self.code.next_page(&repo.id, &repo.default_branch), queries::trpc_client(cx)) else { return };
                if self.pinned() {
                    return;
                }
                self.code.loading_more = true;
                cx.spawn(async move |this, cx| {
                    let (key, input) = (read.key, read.input);
                    let result = cx.background_executor().spawn(async move { api::repositories::code_read(&trpc, "log", &input) }).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Err(err) = &result {
                            crate::action_error::failed_action_err("load", "more commits", err, cx);
                        }
                        this.code.answer_more(key, result.map_err(|err| err.user_message()));
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// The web URL of the shown Code / Commits view
    /// (`/t/<team>/repos/<slug>/<code_href>`).
    fn code_link(&self, repo: &RepoRow, cx: &App) -> Option<String> {
        let base = queries::active_account(cx)?.instance_url.trim_end_matches('/').to_string();
        let collections = Store::try_global(cx)?.collections().clone();
        let row = collections.repository(&repo.id, cx)?;
        let team = collections.teams.read(cx).get(&row.team_id).and_then(|team| team.slug.clone())?;
        let slug = row.slug.clone()?;
        Some(format!("{base}/t/{team}/repos/{slug}/{}", self.code.link_href(&repo.default_branch)))
    }

    /// #EXP-2227 keys on the Code tab (never while a text field has focus):
    /// `t` Go to file, `y` the view at the commit sha, `b` Blame, Esc closes
    /// Go to file.
    fn code_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let keystroke = &event.keystroke;
        let m = keystroke.modifiers;
        if m.control || m.alt || m.platform || m.function || m.shift {
            return;
        }
        // Esc closes Go to file from its own search field too.
        if self.binding.read(cx).state()["tab"].as_str() != Some("code") || (keystroke.key != "escape" && self.typing(cx)) {
            return;
        }
        let Some(repo) = self.repo().cloned() else { return };
        // #EXP-2235: Go to file open: its letters are a query, never `y` / `b`.
        if self.code.route.kind == domain::code_view::CodeRouteKind::Find && keystroke.key != "escape" {
            return;
        }
        let moved = match keystroke.key.as_str() {
            "t" => {
                // #EXP-2235: its field takes the focus once laid out.
                self.focus_find = self.code.route.kind != domain::code_view::CodeRouteKind::Find;
                self.code.open_find();
                true
            }
            "y" => self.code.pin_commit(&repo.default_branch),
            "b" => self.code.blame(),
            "escape" => {
                let closed = self.code.close_find();
                // The field goes away: the page takes the keys back.
                if closed {
                    self.focus_find = false;
                    window.focus(&self.focus, cx);
                }
                closed
            }
            _ => false,
        };
        if moved {
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// A text field of the page has focus (the Go to file input, a picker's
    /// search, the SearchList's query).
    fn typing(&self, cx: &App) -> bool {
        let view = self.view.read(cx);
        let Some(focused) = view.focused() else { return false };
        view.placed_nodes().iter().find(|n| n.index == focused).is_some_and(|n| {
            matches!(
                (n.component.as_str(), n.part.as_deref()),
                ("Input" | "Textarea", Some("field")) | ("Composer", None) | ("NumberField", Some("input")) | ("ChipInput", Some("input")) | ("Select", Some("search")) | ("SearchList", Some("search"))
            )
        })
    }

    /// The data the tree is built from, in its parts ([`DataParts`]).
    fn data(&self, cx: &App) -> DataParts {
        let _span = tracing::trace_span!("repo_page.data").entered();
        let phase = |phase: &str| DataParts { head: json!({"phase": phase}), rows: None, runs: None };
        let repo = match &self.fetched.repo {
            None => return phase("loading"),
            Some(Err(_)) => return phase("failed"),
            Some(Ok(repo)) => repo,
        };
        let copy = &REPO_PAGE.copy;
        let remove = domain::prompts::remove_repository(&repo.full_name);
        let ecode = repo.provider() == "ecode";
        let owner = self.owner(cx);
        let default_branch = self
            .fetched
            .settings
            .as_ref()
            .and_then(|settings| settings.as_ref().ok())
            .map(|settings| settings.default_branch.clone())
            .filter(|branch| !branch.is_empty())
            .unwrap_or_else(|| repo.default_branch.clone());
        let prs = self.pr_rows(repo, &default_branch, cx);
        let ci_rows = self.ci_derived(repo, cx);
        let settings = self.fetched.settings.as_ref().and_then(|settings| settings.as_ref().ok());
        let mut backups: Vec<&api::repositories::RepoBackup> = settings.map(|settings| settings.backups.iter().collect()).unwrap_or_default();
        backups.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        let backups: Vec<Value> = backups
            .into_iter()
            .map(|backup| {
                let refs = if backup.refs == 1 { "1 ref".to_string() } else { format!("{} refs", backup.refs) };
                json!({"key": backup.id, "title": backup.created_at.get(..16).unwrap_or(&backup.created_at).replace('T', " "), "subtitle": format!("{refs} \u{b7} {}", crate::issue_files::format_bytes(backup.bytes))})
            })
            .collect();
        let tab = self.binding.read(cx).state()["tab"].as_str().unwrap_or_default().to_string();
        let (code_tree, commits_tree) = self.code_trees(repo, &tab, cx);
        // #EXP-2176: the sync's server side (the drafts live at `/pane`).
        let now_ms = self.now_ms();
        let sync = settings.map(|settings| {
            let sync = &settings.sync;
            let last = (sync.mode != "none").then(|| match sync.last_synced_at.as_deref().filter(|at| !at.is_empty()) {
                Some(at) => crate::inbox::relative_time_at(at, now_ms),
                None => REPO_PAGE.copy.sync.never.clone(),
            });
            json!({"lastSynced": last, "error": sync.last_error.clone().filter(|error| !error.is_empty()), "hasToken": sync.has_token})
        });
        let runs = (tab == "runs").then(|| self.runs_tree(repo, &ci_rows, self.runs_filter(cx), cx));
        let ci = match &self.fetched.ci {
            None => Value::Null,
            Some(Err(_)) => json!({"failed": true}),
            Some(Ok(ci)) => {
                let suggestions = ci_rows.suggestions.clone().unwrap_or_default();
                let secrets: Vec<Value> = ci.secrets.iter().map(|secret| json!({"name": secret.name, "updated": secret.updated_at})).collect();
                json!({"suggestions": suggestions, "secrets": secrets, "pullRequestSecrets": ci.config.pull_request_secrets.unwrap_or(false)})
            }
        };
        let head = json!({
            "phase": "ready",
            "tab": self.binding.read(cx).state()["tab"].clone(),
            "name": repo.full_name,
            "provider": copy.provider.label(repo.provider()),
            "ecode": ecode,
            "owner": owner,
            "manager": self.manager(cx),
            "codeTree": code_tree["tree"].clone(),
            "codeTabs": code_tree["tabs"].clone(),
            "commitsTree": commits_tree,
            "ci": ci,
            "switches": repo_ci::switches(repo.provider()),
            "defaultBranch": default_branch,
            "cloneUrl": self.clone_url(),
            "backups": backups,
            "sync": sync,
            "removePrompt": {"title": remove.title, "body": remove.body, "confirm": remove.action("remove").label},
        });
        DataParts { head, rows: Some((prs, ci_rows)), runs }
    }
}

/// An eCode repo's heads (`repositories.branches`); a GitHub repo's names
/// (`repositories.listBranches`, no sha).
fn load_branches(trpc: &api::TrpcClient, repo: &RepoRow) -> Result<Vec<RepoBranch>, String> {
    if repo.provider() == "ecode" {
        api::repositories::branch_heads(trpc, &repo.id)
            .map(|heads| heads.into_iter().map(|head| RepoBranch { name: head.name, sha: head.sha }).collect())
            .map_err(|err| err.user_message())
    } else {
        api::repositories::list_branches(trpc, &repo.id)
            .map(|out| out.branches.into_iter().map(|name| RepoBranch { name, sha: String::new() }).collect())
            .map_err(|err| err.user_message())
    }
}

impl Render for RepoPage {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "RepoPage").entered();
        #[cfg(test)]
        self.count(0);
        self.ensure_loaded(cx);
        self.take_tab_request(cx);
        self.ensure_code(cx);
        // #EXP-2234 / #EXP-2235: against the last frame's layout.
        if self.focus_find || self.reveal.is_some() || self.reveal_pr {
            self.settle_code(window, cx);
        }
        let parts = self.data(cx);
        if self.repo().is_some() {
            crate::tab_probe::mark("repository", "head");
            if self.fetched.branches.is_some() {
                crate::tab_probe::content("repository", window);
            }
        }
        // #EXP-2227: the Code screen says whether the repo tabs show above it
        // (`screen.tabs`; always on the desktop's wide layout).
        let code_tabs_hidden = !parts.head["codeTree"].is_null() && parts.head["codeTabs"].as_bool() == Some(false);
        // #PERF-27: the rows by identity, never copied for a render that
        // changed nothing.
        if self.built_light != theme::is_light() {
            self.built_light = theme::is_light();
            (self.built, self.built_from) = (None, None);
        }
        if !self.built_from.as_ref().is_some_and(|built| built.same(&parts)) {
            #[cfg(test)]
            self.count(4);
            let data = parts.assemble();
            if self.built.as_ref() != Some(&data) {
                let _span = tracing::trace_span!("repo_page.build").entered();
                let tree: eui_core::NestedNode = serde_json::from_value(document(&Ink::of(cx), &data)).expect("the repo page parses");
                self.view.update(cx, |view, cx| {
                    view.set_nested(tree, cx);
                });
                self.built = Some(data);
            }
            self.built_from = Some(parts);
        }
        // #EXP-2234 / #EXP-2235: a target whose node this tree just brought
        // is checked on the next render (once this frame laid it out).
        if (self.focus_find && self.built_has("SearchList")) || (self.reveal.is_some() && self.built_has("CodeBlock")) {
            cx.notify();
        }
        // #EXP-2169 ("one look"): the device page's entity heading (the
        // repositories glyph + the full name, no back) over the document.
        let title = self.repo().map(|repo| repo.full_name.clone()).or_else(|| self.key.strip_prefix(BY_NAME).map(str::to_string));
        let heading = title.map(|title| {
            crate::controls::web_rem(crate::scroll_pane::page_heading(gpui_component::Icon::new(crate::icons::registry::SETTINGS_REPOSITORIES), title.into(), cx))
        });
        let tab = self.binding.read(cx).state()["tab"].as_str().unwrap_or_default().to_string();
        let binding = self.binding.clone();
        let on_event = crate::genui_tabs::GenuiTabs::on_change(move |value, _, cx| {
            let tab = domain::repo_page::repo_tab(Some(&value), None);
            binding.update(cx, |binding, cx| binding.update_state(|state| state["tab"] = json!(tab), cx));
        });
        let tabs: Vec<crate::genui_tabs::TabHeader> = REPO_PAGE.tabs.iter().map(|tab| crate::genui_tabs::TabHeader::new(tab.id.clone(), tab.label.clone())).collect();
        let ready = self.repo().is_some() && (tab != "code" || !code_tabs_hidden);
        let tabs = ready.then(|| crate::genui_tabs::GenuiTabs::new(format!("repo-tabs-{}", cx.entity_id()), "repo-tabs", tabs, tab, on_event).render());
        gpui_component::v_flex()
            .w_full()
            .min_w_0()
            .gap_6()
            .track_focus(&self.focus)
            .capture_any_mouse_down(cx.listener(|page, _, window, cx| {
                    if !page.focus.contains_focused(window, cx) {
                        window.focus(&page.focus, cx);
                    }
                }))
            // Capture: Go to file's search field keeps Esc to itself otherwise
            // (web listens in the capture phase too).
            .capture_key_down(cx.listener(|page, event: &gpui::KeyDownEvent, window, cx| page.code_key(event, window, cx)))
            .children(heading)
            .children(tabs)
            .child(self.view.clone())
    }
}

/// #EXP-2176: the bound sync controls that follow the URL draft: the token
/// row (a non-GitHub host) and the options (a mode other than Off needs a URL).
fn sync_draft(state: &mut Value, mode: &str, empty: bool, url: &str) {
    let copy = &REPO_PAGE.copy.sync;
    let blank = url.trim().is_empty();
    let options: Vec<Value> = repo_sync_modes(mode, empty)
        .into_iter()
        .map(|option| json!({"label": copy.mode(option), "value": option, "disabled": option != "none" && blank}))
        .collect();
    state["syncNeedsToken"] = json!(repo_sync_needs_token(Some(url)));
    state["syncOptions"] = json!(options);
}

/// The checks `Chip{dot}` of `state` (`None` = no chip).
fn checks_chip(id: &str, state: Option<&str>) -> Option<Value> {
    let state = state?;
    let chip = REPO_PAGE.copy.checks.of(state)?;
    let dot = match chip.tone.as_str() {
        "green" => "$color.success",
        "amber" => "$color.warning",
        _ => "$color.destructive",
    };
    Some(json!({"id": id, "component": "Chip", "props": {"label": chip.label, "dot": dot}, "style": {"flexShrink": 0, "alignSelf": "center"}}))
}

fn empty(id: &str, icon: &str, title: &str) -> Value {
    json!({"id": id, "component": "EmptyState", "props": {"title": title, "icon": icon, "size": "list"}})
}

fn column(id: &str, children: Vec<Value>) -> Value {
    json!({"id": id, "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 12, "width": "100%", "minWidth": 0}, "children": children})
}

/// The Pull requests tab: the PR tree, or its empty state.
fn pulls_tab(data: &Value) -> Value {
    let rows = data["pulls"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        return column("pulls", vec![empty("pulls_empty", "pr-open", &REPO_PAGE.copy.pulls.empty)]);
    }
    let rows: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(ix, row)| {
            let id = format!("pr_{ix}");
            let mut meta: Vec<Value> = checks_chip(&format!("{id}_checks"), row["checks"].as_str()).into_iter().collect();
            if let Some(pill) = row["pill"].as_str().filter(|pill| !pill.is_empty()) {
                // The merge-train pill: its glyph (the spinner = the
                // `ci-running` concept) then its label, as on web and phones.
                let glyph = match row["pillGlyph"].as_str().unwrap_or_default() {
                    "spinner" => "ci-running",
                    other => other,
                };
                let mut badge = json!({"id": format!("{id}_pill"), "component": "Badge", "props": {"text": pill, "variant": "outline"}, "style": {"flexShrink": 0, "alignSelf": "center"}});
                if !glyph.is_empty() {
                    badge["props"]["icon"] = json!(glyph);
                }
                meta.push(badge);
            }
            json!({"id": id, "component": "Row",
                "props": {"title": row["title"], "identifier": row["identifier"], "subtitle": row["subtitle"], "depth": row["depth"], "pressable": true, "selected": row["selected"].as_bool().unwrap_or(false)},
                "on": {"press": {"event": {"name": "pr", "context": {"key": row["key"]}}}},
                // THE PR node ×4 (web `PrNode`): a 12px ring in the success
                // tone before the identifier.
                "slots": {"leading": {"id": format!("{id}_node"), "component": "Box", "style": {"width": 12, "height": 12, "borderRadius": 9999, "borderWidth": 1.5, "borderColor": "$color.success", "flexShrink": 0, "alignSelf": "center"}},
                    "trailing": {"id": format!("{id}_meta"), "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": 6, "flexShrink": 0}, "children": meta}}})
        })
        .collect();
    column("pulls", vec![json!({"id": "pulls_tree", "component": "Section", "props": {"tree": true}, "children": rows})])
}

/// The Branches tab: the skeleton, the empty state or the rows.
fn branches_tab(data: &Value) -> Value {
    let Some(rows) = data["branches"].as_array() else {
        return column("branches", vec![json!({"id": "branches_skeleton", "component": "Skeleton", "props": {"rows": crate::feedback::SKELETON_ROWS}})]);
    };
    if rows.is_empty() {
        return column("branches", vec![empty("branches_empty", "ui-branch", &REPO_PAGE.copy.branches.empty)]);
    }
    let rows: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(ix, row)| {
            let id = format!("branch_{ix}");
            let mut props = json!({"title": row["name"]});
            if row["sha"].as_str().is_some_and(|sha| !sha.is_empty()) {
                props["subtitle"] = row["sha"].clone();
            }
            if let Some(pr) = row["pr"].as_str() {
                props["meta"] = json!(pr);
            }
            let mut node = json!({"id": id, "component": "Row", "props": props});
            if row["isDefault"].as_bool() == Some(true) {
                node["slots"] = json!({"trailing": {"id": format!("{id}_default"), "component": "Badge", "props": {"text": REPO_PAGE.copy.branches.default, "variant": "secondary"}, "style": {"alignSelf": "center"}}});
            }
            node
        })
        .collect();
    column("branches", vec![json!({"id": "branches_list", "component": "Section", "children": rows})])
}

/// #EXP-2169 / #EXP-2665 the Runs tab: the CI page's runs list of this
/// repository (`ci_page::runs_tree`, ci-page-view.json).
fn runs_tab(data: &Value) -> Value {
    column("runs", vec![data["runsTree"].clone()])
}

/// #EXP-1617 the Settings tab's `CI` `Section` (pipelines, required checks,
/// the switches), then the `Secrets` one (#EXP-2532).
fn ci_sections(data: &Value) -> Vec<Value> {
    let copy = |path: &str| repo_ci::copy(path);
    let manager = data["manager"].as_bool() == Some(true);
    let mut children = Vec::new();
    let pipelines = data["pipelines"].as_array().cloned().unwrap_or_default();
    if pipelines.is_empty() {
        children.push(json!({"id": "ci_pipelines_none", "component": "Text", "props": {"text": copy("ci.noPipeline"), "variant": "muted"}}));
    } else {
        let rows: Vec<Value> = pipelines
            .iter()
            .enumerate()
            .map(|(ix, row)| {
                let id = format!("ci_pipeline_{ix}");
                let mut node = json!({"id": id, "component": "Row", "props": {"title": row["name"]}});
                if let Some(chip) = checks_chip(&format!("{id}_checks"), row["state"].as_str()) {
                    node["slots"] = json!({"trailing": chip});
                }
                node
            })
            .collect();
        children.push(json!({"id": "ci_pipelines", "component": "Section", "style": {"width": "100%"}, "children": rows}));
    }
    let ci = &data["ci"];
    if ci.is_null() {
        children.push(json!({"id": "ci_skeleton", "component": "Skeleton", "props": {"rows": 2}}));
    } else if ci["failed"].as_bool() != Some(true) {
        children.push(json!({"id": "ci_required", "component": "SettingsRow", "props": {"label": copy("ci.required.label"), "description": copy("ci.required.description"), "stackBelow": "md"},
            "children": [{"id": "ci_required_input", "component": "ChipInput",
                "props": {"name": "requiredChecks", "values": {"@path": "/pane/required"}, "placeholder": copy("ci.required.placeholder"), "suggestions": ci["suggestions"], "disabled": !manager},
                "on": {"change": {"event": {"name": "required"}}}}]}));
        for switch in data["switches"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            children.push(json!({"id": format!("ci_{switch}"), "component": "SettingsRow", "props": {"label": copy(&format!("ci.{switch}.label")), "description": copy(&format!("ci.{switch}.description"))},
                "children": [{"id": format!("ci_{switch}_switch"), "component": "Switch", "props": {"label": "", "name": switch, "checked": {"@path": format!("/pane/{switch}")}, "disabled": !manager || (switch == "pullRequestSecrets" && ci["pullRequestSecrets"].as_bool() != Some(true))},
                    "on": {"change": {"event": {"name": "ci_switch", "context": {"key": switch}}}}}]}));
        }
    }
    let mut sections = vec![json!({"id": "ci", "component": "Section", "props": {"title": copy("ci.section")}, "children": children})];
    if !ci.is_null() && ci["failed"].as_bool() != Some(true) {
        sections.push(secrets_section(ci, manager));
    }
    sections
}

/// #EXP-2532 (web `secretsSection`): the Secrets `Section` (count = the
/// secrets), a `Row` per secret (meta = updated, relative; a ghost sm Delete
/// trailing for managers) or the muted empty line; Add secret = the
/// Section's action (managers).
fn secrets_section(ci: &Value, manager: bool) -> Value {
    let copy = |path: &str| repo_ci::copy(path);
    let secrets = ci["secrets"].as_array().cloned().unwrap_or_default();
    let rows: Vec<Value> = if secrets.is_empty() {
        vec![json!({"id": "ci_secrets_none", "component": "Text", "props": {"text": copy("ci.secrets.empty"), "variant": "muted"}})]
    } else {
        secrets
            .iter()
            .enumerate()
            .map(|(ix, secret)| {
                let id = format!("ci_secret_{ix}");
                let mut row = json!({"id": id, "component": "Row", "props": {"title": secret["name"], "meta": {"@call": "formatRelativeTime", "args": {"value": secret["updated"]}}}});
                if manager {
                    row["slots"] = json!({"trailing": {"id": format!("{id}_delete"), "component": "Button", "props": {"label": copy("ci.secrets.delete"), "variant": "ghost", "size": "sm"},
                        "on": {"press": {"event": {"name": "secret_delete", "context": {"key": secret["name"]}}}}}});
                }
                row
            })
            .collect()
    };
    let mut section = json!({"id": "ci_secrets", "component": "Section", "props": {"title": copy("ci.secrets.title")}, "children": rows});
    if !secrets.is_empty() {
        section["props"]["count"] = json!(secrets.len());
    }
    if manager {
        section["props"]["actionLabel"] = json!(copy("ci.secrets.add"));
        section["on"] = json!({"action": {"event": {"name": "secret_add"}}});
    }
    section
}

/// The Add secret `Dialog`: name (validated), the value as a password,
/// Cancel / Save.
fn secret_dialog() -> Value {
    let copy = |path: &str| repo_ci::copy(path);
    json!({"id": "secret_dialog", "component": "Dialog", "props": {"title": copy("ci.secrets.add"), "open": {"@path": "/pane/secretOpen"}},
        "on": {"change": {"event": {"name": "secret_dialog"}}},
        "children": [{"id": "secret_form", "component": "Form", "props": {"name": "secret"}, "on": {"submit": {"event": {"name": "secret_save"}}},
            "children": [{"id": "secret_fields", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%", "gap": 12}, "children": [
                {"id": "secret_name", "component": "Input", "props": {"label": copy("ci.secrets.name"), "name": "name", "placeholder": "NPM_TOKEN", "value": {"@path": "/pane/secretName"}},
                    "on": {"change": {"event": {"name": "secret_edit", "context": {"key": "name"}}}}},
                {"id": "secret_invalid", "component": "Text", "visible": {"@path": "/pane/secretInvalid"}, "props": {"text": copy("ci.secrets.invalid"), "variant": "caption", "tone": "danger"}},
                {"id": "secret_value", "component": "Input", "props": {"type": "password", "label": copy("ci.secrets.value"), "name": "value", "value": {"@path": "/pane/secretValue"}},
                    "on": {"change": {"event": {"name": "secret_edit", "context": {"key": "value"}}}}},
                {"id": "secret_actions", "component": "FormActions", "props": {"submit": copy("ci.secrets.save"), "cancel": true}, "on": {"cancel": {"event": {"name": "secret_cancel"}}}},
            ]}]}]})
}

/// A `SettingsRow` over `children`.
fn setting(id: &str, label: &str, children: Vec<Value>) -> Value {
    json!({"id": id, "component": "SettingsRow", "props": {"label": label}, "children": children})
}

/// #EXP-2176 (repo-page.json SYNC): the `Sync with GitHub` `Section` (the
/// mode, its URL, a non-GitHub remote's token, Last synced while on), then a
/// failure's `Alert`.
fn sync_section(data: &Value, owner: bool) -> Vec<Value> {
    let copy = &REPO_PAGE.copy;
    let sync = &data["sync"];
    let mut rows = vec![
        setting("sync_mode", &copy.settings.sync_mode, vec![json!({"id": "sync_mode_select", "component": "Select",
            "props": {"name": "syncMode", "label": copy.settings.sync_mode, "value": {"@path": "/pane/syncMode"}, "options": {"@path": "/pane/syncOptions"}, "disabled": !owner, "triggerVariant": "pill"},
            "on": {"change": {"event": {"name": "sync_mode"}}}})]),
        setting("sync_url", &copy.settings.sync_url, vec![json!({"id": "sync_url_input", "component": "Input",
            "props": {"label": copy.settings.sync_url, "name": "syncUrl", "placeholder": "https://github.com/owner/name", "value": {"@path": "/pane/syncUrl"}, "disabled": !owner, "size": "sm", "variant": "box"},
            "style": {"width": 320, "maxWidth": "100%"},
            "on": {"change": {"event": {"name": "sync_url_edit"}}, "submit": {"event": {"name": "sync_url_save"}}, "blur": {"event": {"name": "sync_url_save"}}}})]),
    ];
    let placeholder = if sync["hasToken"].as_bool() == Some(true) { copy.sync.token_saved.as_str() } else { "" };
    let mut token = setting("sync_token", &copy.settings.sync_token, vec![json!({"id": "sync_token_input", "component": "Input",
        "props": {"type": "password", "label": copy.settings.sync_token, "name": "syncToken", "placeholder": placeholder, "value": {"@path": "/pane/syncToken"}, "disabled": !owner, "size": "sm", "variant": "box"},
        "style": {"width": 320, "maxWidth": "100%"},
        "on": {"change": {"event": {"name": "sync_token_edit"}}, "submit": {"event": {"name": "sync_token_save"}}, "blur": {"event": {"name": "sync_token_save"}}}})]);
    token["visible"] = json!({"@path": "/pane/syncNeedsToken"});
    rows.push(token);
    if let Some(last) = sync["lastSynced"].as_str() {
        rows.push(setting("sync_last", &copy.settings.last_synced, vec![json!({"id": "sync_last_text", "component": "Text", "props": {"text": last, "variant": "caption"}})]));
    }
    let mut out = vec![json!({"id": "sync", "component": "Section", "props": {"title": copy.settings.sync}, "children": rows})];
    if let Some(error) = sync["error"].as_str() {
        out.push(json!({"id": "sync_failed", "component": "Alert", "props": {"type": "error", "title": copy.sync.failed, "message": error}}));
    }
    out
}

/// The Settings tab: provider, default branch, then an eCode repo's clone
/// URL, backups and Sync with GitHub.
fn settings_tab(data: &Value) -> Value {
    let copy = &REPO_PAGE.copy.settings;
    let owner = data["owner"].as_bool() == Some(true);
    let mut rows = vec![setting("set_provider", &copy.provider, vec![json!({"id": "set_provider_badge", "component": "Badge", "props": {"text": data["provider"], "variant": "secondary"}})])];
    let options: Vec<Value> = data["branchNames"].as_array().into_iter().flatten().map(|name| json!({"label": name, "value": name})).collect();
    rows.push(setting("set_branch", &copy.default_branch, vec![json!({"id": "set_branch_select", "component": "Select",
        "props": {"name": "defaultBranch", "label": copy.default_branch, "value": data["defaultBranch"], "options": options, "disabled": !owner, "triggerVariant": "pill"},
        "on": {"change": {"event": {"name": "branch"}}}})]));
    if data["ecode"].as_bool() == Some(true) {
        rows.push(setting("set_clone", &copy.clone_url, vec![json!({"id": "set_clone_row", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": 8, "minWidth": 0},
            "children": [
                {"id": "set_clone_url", "component": "Text", "props": {"text": data["cloneUrl"], "variant": "code", "lines": 1}},
                {"id": "set_clone_copy", "component": "Button", "props": {"icon": "ui-copy", "variant": "ghost", "size": "icon", "label": copy.clone_url}, "on": {"press": {"event": {"name": "copy"}}}},
            ]})]));
        let backups = data["backups"].as_array().cloned().unwrap_or_default();
        let backup_rows: Vec<Value> = if backups.is_empty() {
            vec![json!({"id": "set_backups_none", "component": "Text", "props": {"text": copy.no_backups, "variant": "muted"}})]
        } else {
            let rows: Vec<Value> = backups
                .iter()
                .enumerate()
                .map(|(ix, backup)| {
                    let id = format!("backup_{ix}");
                    let mut node = json!({"id": id, "component": "Row", "props": {"title": backup["title"], "subtitle": backup["subtitle"]}});
                    if owner {
                        node["slots"] = json!({"trailing": {"id": format!("{id}_restore"), "component": "Button", "props": {"label": copy.restore, "variant": "outline", "size": "sm"},
                            "on": {"press": {"event": {"name": "restore", "context": {"key": backup["key"]}}}}}});
                    }
                    node
                })
                .collect();
            vec![json!({"id": "set_backups_list", "component": "Section", "style": {"width": "100%"}, "children": rows})]
        };
        rows.push(json!({"id": "set_backups", "component": "SettingsRow", "props": {"label": copy.backups, "stackBelow": "xl"}, "children": backup_rows}));
        if data["sync"].is_object() {
            rows.extend(sync_section(data, owner));
        }
    }
    rows.extend(ci_sections(data));
    // #EXP-2171: removing the repository (its sharer or a team owner) asks
    // first (prompts.json `remove-repository`).
    if data["manager"].as_bool() == Some(true) {
        rows.push(setting("set_remove", &copy.remove, vec![json!({"id": "set_remove_button", "component": "Button", "props": {"label": data["removePrompt"]["confirm"], "variant": "destructive", "size": "sm"},
            "on": {"press": {"event": {"name": "remove"}}}})]));
    }
    column("settings", rows)
}

/// The page's tree for `data` (`phase`: loading | failed | ready).
fn document(ink: &Ink, data: &Value) -> Value {
    let root = |children: Vec<Value>| json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%", "minWidth": 0, "gap": 8}, "children": children});
    match data["phase"].as_str() {
        Some("ready") => {}
        Some("failed") => return root(vec![failed_state(ink, "failed", "settings-repositories", &REPO_PAGE.copy.pulls.empty, json!(true))]),
        _ => return root(vec![json!({"id": "skeleton", "component": "Skeleton", "props": {"rows": crate::feedback::SKELETON_ROWS}})]),
    }
    // #EXP-2169: the title is the page's entity heading (drawn natively
    // above, the device page's); the provider lives in the Settings tab.
    // #EXP-2169: the tab switcher is the app's segmented capsule (drawn
    // natively above, web's `SegmentedControl`); the document holds the
    // current tab's panel.
    let panel = match data["tab"].as_str().unwrap_or_default() {
        "code" => column("code_tab", vec![data["codeTree"].clone()]),
        "commits" => column("commits_tab", vec![data["commitsTree"].clone()]),
        "runs" => runs_tab(data),
        "branches" => branches_tab(data),
        "settings" => settings_tab(data),
        _ => pulls_tab(data),
    };
    let restore = json!({"id": "restore_alert", "component": "AlertDialog",
        "props": {"open": {"@path": "/pane/restoreOpen"}, "title": REPO_PAGE.copy.settings.restore_title, "confirmLabel": REPO_PAGE.copy.settings.restore_confirm, "destructive": true},
        "on": {"confirm": {"event": {"name": "restore_confirm"}}, "cancel": {"event": {"name": "restore_cancel"}}}});
    let delete = json!({"id": "secret_delete_alert", "component": "AlertDialog",
        "props": {"open": {"@path": "/pane/deleteOpen"}, "title": repo_ci::copy("ci.secrets.deleteTitle"), "confirmLabel": repo_ci::copy("ci.secrets.deleteConfirm"), "cancelLabel": repo_ci::copy("ci.secrets.cancel"), "destructive": true},
        "on": {"confirm": {"event": {"name": "delete_confirm"}}, "cancel": {"event": {"name": "delete_cancel"}}}});
    let remove = json!({"id": "remove_alert", "component": "AlertDialog",
        "props": {"open": {"@path": "/pane/removeOpen"}, "title": data["removePrompt"]["title"], "description": data["removePrompt"]["body"], "confirmLabel": data["removePrompt"]["confirm"], "destructive": true},
        "on": {"confirm": {"event": {"name": "remove_confirm"}}, "cancel": {"event": {"name": "remove_cancel"}}}});
    root(vec![panel, restore, delete, remove, secret_dialog()])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> Value {
        json!({"phase": "ready", "tab": "pulls", "name": "web", "provider": "Exponential", "ecode": true, "owner": true,
            "pulls": [{"key": "p1", "identifier": "#2", "title": "Root", "subtitle": "exp/a → main", "depth": 0, "checks": "success", "pill": "Checks running", "pillGlyph": "spinner"},
                      {"key": "p2", "identifier": "#3", "title": "Child", "subtitle": "exp/b → exp/a", "depth": 1, "checks": null, "pill": "Draft", "pillGlyph": "pr-draft"}],
            "branches": [{"name": "main", "sha": "0123456", "isDefault": true, "pr": null}],
            "defaultBranch": "main", "branchNames": ["main"], "cloneUrl": "exp://acme/web",
            "backups": [{"key": "b1", "title": "2026-11-12 10:00", "subtitle": "3 refs · 4 KB"}],
            "sync": {"lastSynced": "5m", "error": "remote rejected", "hasToken": true},
            "manager": true, "switches": ["githubStatuses", "actionsRunners", "pullRequestSecrets"],
            "runsTree": crate::ci_page::runs_tree(&domain::ci_page::scenario(), &crate::ci_page::RunsState { repository_id: Some("repo-engine".into()), ..Default::default() }),
            "codeTree": domain::code_view::CODE_VIEW["cases"][0]["screen"]["tree"].clone(),
            "codeTabs": true,
            "commitsTree": domain::code_view::CODE_VIEW["commitsCases"][0]["tree"].clone(),
            "pipelines": [{"name": "ci", "state": "pending"}, {"name": "nightly", "state": "failure"}],
            "ci": {"suggestions": [{"label": "lint", "value": "lint"}], "secrets": [{"name": "NPM_TOKEN", "updated": "2026-11-12T09:00:00.000Z"}]},
            "removePrompt": {"title": "Remove acme/web from this team?", "body": "Its pull requests and runs go with it.", "confirm": "Remove"}})
    }

    /// #EXP-2861: pull request secrets go on only in the web app (an
    /// owner's); here the switch is disabled while off and can go off.
    #[test]
    fn pull_request_secrets_only_go_off_here() {
        fn switch(sections: &[Value]) -> Value {
            let ci = &sections[0]["children"];
            let row = ci.as_array().unwrap().iter().find(|c| c["id"] == "ci_pullRequestSecrets").unwrap().clone();
            row["children"][0]["props"]["disabled"].clone()
        }
        assert_eq!(switch(&ci_sections(&ready())), json!(true));
        let mut on = ready();
        on["ci"]["pullRequestSecrets"] = json!(true);
        assert_eq!(switch(&ci_sections(&on)), json!(false));
        // The other switches stay a manager's.
        let ci = &ci_sections(&ready())[0]["children"];
        let statuses = ci.as_array().unwrap().iter().find(|c| c["id"] == "ci_githubStatuses").unwrap();
        assert_eq!(statuses["children"][0]["props"]["disabled"], json!(false));
    }

    /// #EXP-2532: Secrets is its own `Section` after CI: a `Row` per secret
    /// with a ghost sm Delete, Add secret = the Section's action; no Table.
    #[test]
    fn the_secrets_are_their_own_section() {
        let sections = ci_sections(&ready());
        let ids: Vec<&str> = sections.iter().filter_map(|s| s["id"].as_str()).collect();
        assert_eq!(ids, ["ci", "ci_secrets"]);
        let secrets = &sections[1];
        assert_eq!(secrets["component"], "Section");
        assert_eq!(secrets["props"]["title"], repo_ci::copy("ci.secrets.title"));
        assert_eq!(secrets["props"]["count"], 1);
        assert_eq!(secrets["props"]["actionLabel"], repo_ci::copy("ci.secrets.add"));
        assert_eq!(secrets["on"]["action"]["event"]["name"], "secret_add");
        let row = &secrets["children"][0];
        assert_eq!(row["component"], "Row");
        assert_eq!(row["props"]["title"], "NPM_TOKEN");
        assert_eq!(row["props"]["meta"]["@call"], "formatRelativeTime");
        let delete = &row["slots"]["trailing"];
        assert_eq!((delete["props"]["variant"].as_str(), delete["props"]["size"].as_str()), (Some("ghost"), Some("sm")));
        assert_eq!(delete["on"]["press"]["event"]["context"]["key"], "NPM_TOKEN");
        let text = serde_json::to_string(&sections).unwrap();
        assert!(!text.contains("\"Table\"") && !text.contains("\"Heading\""));

        let mut member = ready();
        member["manager"] = json!(false);
        member["ci"]["secrets"] = json!([]);
        let secrets = &ci_sections(&member)[1];
        assert!(secrets["props"].get("actionLabel").is_none() && secrets["props"].get("count").is_none() && secrets.get("on").is_none());
        assert_eq!(secrets["children"][0]["id"], "ci_secrets_none");
        let mut loading = ready();
        loading["ci"] = Value::Null;
        assert_eq!(ci_sections(&loading).len(), 1);
    }

    #[test]
    fn the_document_raises_no_unexpected_issue() {
        let ink = super::super::readiness::tests::test_ink();
        let mut bare = ready();
        bare["pulls"] = json!([]);
        bare["branches"] = json!([]);
        bare["backups"] = json!([]);
        bare["ecode"] = json!(false);
        bare["runsTree"] = crate::ci_page::runs_tree(&domain::ci_page::CiPageInput::default(), &crate::ci_page::RunsState { repository_id: Some("repo-engine".into()), ..Default::default() });
        bare["pipelines"] = json!([]);
        bare["ci"] = json!({"suggestions": [], "secrets": []});
        bare["manager"] = json!(false);
        bare["switches"] = json!([]);
        let mut skeleton = ready();
        skeleton["branches"] = Value::Null;
        skeleton["ci"] = Value::Null;
        let mut failed_ci = ready();
        failed_ci["ci"] = json!({"failed": true});
        let tabs = |data: Value| -> Vec<Value> {
            ["code", "pulls", "commits", "runs", "branches", "settings"]
                .into_iter()
                .map(|tab| {
                    let mut data = data.clone();
                    if data["phase"] == "ready" {
                        data["tab"] = json!(tab);
                    }
                    data
                })
                .collect()
        };
        let cases: Vec<Value> = [ready(), bare, skeleton, failed_ci, json!({"phase": "loading"}), json!({"phase": "failed"})].into_iter().flat_map(tabs).collect();
        for data in cases {
            let tree = document(&ink, &data);
            let bound = super::super::doc::bound_values(&tree);
            let mut surface = eui_core::surface::Surface::new("settings-repo", Default::default());
            let outcome = surface.set_nested(serde_json::from_value(tree).expect("parses"));
            let issues = super::super::doc::unexpected_issues(&bound, &outcome.issues);
            assert!(issues.is_empty(), "{issues:?}");
        }
    }
}

/// #EXP-2242: how many repositories' pages [`RepoScreen`] keeps.
const KEPT_PAGES: usize = 4;

/// #EXP-2171 `Screen::Repository`: a repository's page as its own work tab
/// (sidebar-menus.json `tabs.pages`), the same document as the Settings one.
/// #EXP-2242: the last [`KEPT_PAGES`] repositories keep their page (the shown
/// one last), so a switch back shows it at once and re-reads behind it.
pub(crate) struct RepoScreen {
    pages: Vec<(String, Entity<RepoPage>)>,
    /// The account the kept pages were read as.
    account: Option<String>,
    scroll: gpui::ScrollHandle,
}

impl RepoScreen {
    pub(crate) fn new(_window: &mut Window, _cx: &mut gpui::Context<Self>) -> Self {
        Self { pages: Vec::new(), account: None, scroll: gpui::ScrollHandle::new() }
    }

    /// Point the tab at `repository_id`; the same id is a no-op.
    pub(crate) fn set_repository(&mut self, repository_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let account = Store::try_global(cx).and_then(|store| store.session(cx).account_id().map(str::to_string));
        if account != self.account {
            self.account = account;
            self.pages.clear();
        }
        if self.pages.last().is_some_and(|(id, _)| *id == repository_id) {
            return;
        }
        match self.pages.iter().position(|(id, _)| *id == repository_id) {
            Some(index) => {
                let kept = self.pages.remove(index);
                kept.1.update(cx, |page, cx| page.revisit(cx));
                self.pages.push(kept);
            }
            None => {
                let nav = crate::navigation::nav_for_window(window, cx);
                let key = repository_id.clone();
                let scroll = self.scroll.clone();
                let page = cx.new(|cx| {
                    let mut page = RepoPage::new(nav, key, window, cx);
                    page.screen = true;
                    page.set_outer_scroll(scroll);
                    page
                });
                self.pages.push((repository_id, page));
                if self.pages.len() > KEPT_PAGES {
                    self.pages.remove(0);
                }
            }
        }
        self.scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
        cx.notify();
    }
}

impl Render for RepoScreen {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "RepoScreen").entered();
        let body = match self.pages.last() {
            Some((_, page)) => page.clone().into_any_element(),
            None => div().into_any_element(),
        };
        crate::scroll_pane::page_scaffold("repository-page-scroll", &self.scroll, div().w_full().child(body), window, cx)
    }
}

/// #EXP-2234 / #EXP-2235: the Code tab in a real window, the page in its
/// work tab's scroller (code-view.json's `world` as the reads' answers).
#[cfg(test)]
mod code_tests {
    use std::time::Duration;

    use domain::code_view::CodeRouteKind;
    use gpui::{px, Entity, VisualTestContext};

    use super::{RepoPage, RepoPageShot, RepoScreen};

    fn frame(cx: &mut VisualTestContext) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }

    /// The repo page opened by the drive `drive` (`blob:<path>#L16-L22`, …)
    /// in a `height`-px window, its Code reads answered.
    fn open<'a>(drive: &str, height: f32, cx: &'a mut gpui::TestAppContext) -> (Entity<RepoScreen>, Entity<RepoPage>, &'a mut VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (screen, cx) = cx.add_window_view(|window, cx| RepoScreen::new(window, cx));
        cx.simulate_resize(gpui::size(px(1280.), px(height)));
        let key = format!("{}engine:{drive}", super::BY_NAME);
        screen.update_in(cx, |screen, window, cx| screen.set_repository(key, window, cx));
        let page = screen.read_with(cx, |screen, _| screen.pages.last().map(|(_, page)| page.clone()).expect("the page"));
        page.update(cx, |page, cx| {
            page.show(
                RepoPageShot {
                    repo: serde_json::json!({"id": "r1", "fullName": "acme/engine", "provider": "ecode", "defaultBranch": "main", "boards": []}),
                    owner: true,
                    tab: "code",
                    pulls: Vec::new(),
                    branches: Some(vec![("main", "")]),
                    settings: None,
                    runs: Vec::new(),
                    jobs: Vec::new(),
                    ci: None,
                    now_ms: Some(1_764_417_600_000),
                },
                cx,
            );
            page.code.load_fixture_world();
            cx.notify();
        });
        for _ in 0..4 {
            frame(cx);
        }
        (screen, page, cx)
    }

    /// #EXP-2242: a repository seen before keeps its page (the same entity
    /// on the way back), the last `KEPT_PAGES` of them.
    #[gpui::test]
    fn the_screen_keeps_a_page_per_repository(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (screen, cx) = cx.add_window_view(|window, cx| RepoScreen::new(window, cx));
        fn show(screen: &Entity<RepoScreen>, id: &str, cx: &mut VisualTestContext) -> gpui::EntityId {
            screen.update_in(cx, |screen, window, cx| screen.set_repository(id.to_string(), window, cx));
            screen.read_with(cx, |screen, _| screen.pages.last().map(|(_, page)| page.entity_id()).expect("the page"))
        }
        let first = show(&screen, "a", cx);
        assert_ne!(show(&screen, "b", cx), first);
        assert_eq!(show(&screen, "a", cx), first, "the way back shows the kept page");
        for id in ["c", "d", "e", "f"] {
            show(&screen, id, cx);
        }
        assert_eq!(screen.read_with(cx, |screen, _| screen.pages.len()), super::KEPT_PAGES);
        assert_ne!(show(&screen, "a", cx), first, "the oldest page went");
    }

    /// Line `line`'s top in the window, and the scroller's viewport.
    fn line_and_viewport(screen: &Entity<RepoScreen>, page: &Entity<RepoPage>, line: u64, cx: &mut VisualTestContext) -> (f32, f32, f32) {
        let viewport = screen.read_with(cx, |screen, _| screen.scroll.bounds());
        let top = page.read_with(cx, |page, cx| {
            let view = page.view.read(cx);
            let (at, frame) = view
                .placed_nodes()
                .iter()
                .filter(|n| !n.removed && n.owner_component.as_deref() == Some("CodeBlock") && n.part.as_deref() == Some("line"))
                .filter_map(|n| Some((n.props.get("line")?.as_u64()?, view.frame(n.index)?)))
                .find(|(_, frame)| frame.h > 0.0)
                .expect("the CodeBlock's lines");
            f32::from(view.origin().y) + frame.y + (line as f32 - at as f32) * frame.h
        });
        (top, f32::from(viewport.origin.y), f32::from(viewport.origin.y + viewport.size.height))
    }

    /// #EXP-2234: `blob/…#L16-L22` scrolls line 16 into view on open (it
    /// sits below the fold of a 420-px window); without a selection the
    /// page stays at its top.
    #[gpui::test]
    fn a_deep_link_scrolls_its_first_line_into_view(cx: &mut gpui::TestAppContext) {
        let (screen, page, cx) = open("blob:src/pack/reader.ts#L16-L22", 420., cx);
        assert_eq!(page.read_with(cx, |page, _| page.code.route.selection.clone()), Some("L16-L22".to_string()));
        let offset = screen.read_with(cx, |screen, _| f32::from(screen.scroll.offset().y));
        let (top, viewport_top, viewport_bottom) = line_and_viewport(&screen, &page, 16, cx);
        let state = page.read_with(cx, |page, _| (page.reveal.clone(), page.settle_tries, page.outer.is_some(), page.built_has("CodeBlock")));
        let max = screen.read_with(cx, |screen, _| screen.scroll.max_offset());
        assert!(offset < 0., "the page scrolled ({offset}; line 16 at {top}, viewport {viewport_top}..{viewport_bottom}, {state:?}, max {max:?})");
        assert!(top >= viewport_top && top < viewport_bottom, "line 16 at {top} shows in {viewport_top}..{viewport_bottom}");
        assert!(page.read_with(cx, |page, _| page.reveal.is_none()), "revealed once");
        // A press on a line (the selection from inside) does not jump.
        screen.update(cx, |screen, _| screen.scroll.set_offset(gpui::point(px(0.), px(0.))));
        page.update(cx, |page, cx| {
            page.code.route.selection = Some("L30".into());
            cx.notify();
        });
        frame(cx);
        assert_eq!(screen.read_with(cx, |screen, _| f32::from(screen.scroll.offset().y)), 0.);
    }

    #[gpui::test]
    fn a_file_without_a_selection_opens_at_its_top(cx: &mut gpui::TestAppContext) {
        let (screen, page, cx) = open("blob:src/pack/reader.ts", 420., cx);
        assert!(page.read_with(cx, |page, _| page.reveal.is_none()));
        assert_eq!(screen.read_with(cx, |screen, _| f32::from(screen.scroll.offset().y)), 0.);
    }

    /// Draw, answer the reads the new route needs (`files`), draw again.
    fn answer(page: &Entity<RepoPage>, cx: &mut VisualTestContext) {
        frame(cx);
        page.update(cx, |page, cx| {
            page.code.load_fixture_world();
            cx.notify();
        });
        for _ in 0..3 {
            frame(cx);
        }
    }

    /// The SearchList's field has the focus.
    fn find_focused(page: &Entity<RepoPage>, cx: &mut VisualTestContext) -> bool {
        page.read_with(cx, |page, cx| {
            let view = page.view.read(cx);
            view.focused().and_then(|index| view.placed_nodes().iter().find(|n| n.index == index)).is_some_and(|n| n.component == "SearchList" && n.part.as_deref() == Some("search"))
        })
    }

    /// #EXP-2235: `t` (the real key path, the page focused as a click does)
    /// opens Go to file with its field focused; typing filters at once; Esc
    /// returns, and the page has the keys again. The Go to file button does
    /// the same.
    #[gpui::test]
    fn go_to_file_focuses_its_field(cx: &mut gpui::TestAppContext) {
        let (_screen, page, cx) = open("code", 900., cx);
        page.update_in(cx, |page, window, cx| window.focus(&page.focus, cx));
        cx.simulate_keystrokes("t");
        answer(&page, cx);
        assert_eq!(page.read_with(cx, |page, _| page.code.route.kind), CodeRouteKind::Find);
        assert!(find_focused(&page, cx), "`t` focuses Go to file's field");
        // The page's `y` / `b` stay quiet while Go to file is open, even
        // with the focus back on the page.
        page.update_in(cx, |page, window, cx| window.focus(&page.focus, cx));
        cx.simulate_keystrokes("y b");
        frame(cx);
        assert_eq!(page.read_with(cx, |page, _| (page.code.route.kind, page.code.route.r#ref.clone())), (CodeRouteKind::Find, String::new()));
        page.update_in(cx, |page, window, cx| {
            let id = page.view.read(cx).placed_nodes().iter().find(|n| n.component == "SearchList" && n.part.as_deref() == Some("search")).map(|n| n.id.clone()).unwrap();
            page.view.update(cx, |view, cx| view.focus_field(&id, window, cx));
        });
        cx.simulate_input("reader");
        for _ in 0..3 {
            frame(cx);
        }
        assert_eq!(page.read_with(cx, |page, _| page.code.query.clone()), "reader", "typing filters at once");
        cx.simulate_keystrokes("escape");
        frame(cx);
        assert_eq!(page.read_with(cx, |page, _| (page.code.route.kind, page.code.query.clone())), (CodeRouteKind::Tree, String::new()));
        assert!(page.update_in(cx, |page, window, cx| page.focus.contains_focused(window, cx)), "the page has the keys again");

        // The Go to file button.
        let button = page.read_with(cx, |page, cx| page.view.read(cx).placed_nodes().iter().find(|n| !n.removed && n.id == "code-goto").map(|n| n.index).expect("the Go to file button"));
        page.update_in(cx, |page, window, cx| page.view.update(cx, |view, cx| view.press(button, window, cx)));
        answer(&page, cx);
        assert_eq!(page.read_with(cx, |page, _| page.code.route.kind), CodeRouteKind::Find);
        assert!(find_focused(&page, cx), "the button focuses Go to file's field");
        cx.simulate_input("lib");
        for _ in 0..3 {
            frame(cx);
        }
        assert_eq!(page.read_with(cx, |page, _| page.code.query.clone()), "lib");
    }
}

/// #EXP-2652 (GlitchTip DESKTOP-4P, a 3.1 s hang in `render(RepoPage)`):
/// the page derives its rows ONCE per change of what they read, not per
/// render; a frame with nothing changed, a tab switch or a draft reuses
/// them (machine-independent: counts, not times;
/// `repo_page_bench` has the times).
#[cfg(test)]
mod derived_tests {
    use std::time::Duration;

    use gpui::{px, Entity, VisualTestContext};
    use serde_json::json;

    use super::{RepoPage, RepoPageShot, RepoScreen};

    fn frame(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }

    fn shot(prs: usize, tab: &'static str) -> RepoPageShot {
        let pulls = (0..prs)
            .map(|i| {
                serde_json::from_value(json!({
                    "id": format!("p{i}"), "team_id": "t1", "repository_id": "r1", "number": i, "state": if i % 4 == 0 { "open" } else { "merged" },
                    "title": format!("PR {i}"), "head": format!("exp/b{i}"), "base": "main", "checks_state": "success",
                }))
                .expect("a PR row")
            })
            .collect();
        let runs = (0..200)
            .map(|r| {
                serde_json::from_value(json!({"id": format!("run{r}"), "team_id": "t1", "repository_id": "r1", "number": r, "name": if r % 2 == 0 { "test" } else { "build" }, "state": "passed", "ref": "refs/heads/main", "trigger": "push", "provider": "exponential"}))
                    .expect("a run row")
            })
            .collect();
        let jobs = (0..1000)
            .map(|j| {
                serde_json::from_value(json!({"id": format!("job{j}"), "team_id": "t1", "run_id": format!("run{}", j / 5), "key": format!("k{}", j % 5), "check": format!("check {}", j % 5), "position": j % 5, "status": "completed", "conclusion": "success"}))
                    .expect("a job row")
            })
            .collect();
        RepoPageShot {
            repo: json!({"id": "r1", "fullName": "acme/engine", "provider": "ecode", "defaultBranch": "main", "boards": []}),
            owner: true,
            tab,
            pulls,
            branches: Some(vec![("main", "0123456789ab"), ("exp/b0", "aaaaaaaaaaaa"), ("exp/b4", "bbbbbbbbbbbb")]),
            settings: None,
            runs,
            jobs,
            ci: Some(json!({"config": {"requiredChecks": ["check 0"]}, "secrets": []})),
            now_ms: Some(1_764_417_600_000),
        }
    }

    fn tab(page: &Entity<RepoPage>, tab: &'static str, cx: &mut VisualTestContext) {
        page.update(cx, |page, cx| page.binding.update(cx, |binding, cx| binding.update_state(|state| state["tab"] = json!(tab), cx)));
    }

    #[gpui::test]
    fn a_render_reuses_the_rows_until_they_change(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (screen, cx) = cx.add_window_view(|window, cx| RepoScreen::new(window, cx));
        cx.simulate_resize(gpui::size(px(1280.), px(900.)));
        let counts = |page: &Entity<RepoPage>, cx: &mut VisualTestContext| page.read_with(cx, |page, _| page.counts.get());
        screen.update_in(cx, |screen, window, cx| screen.set_repository(format!("{}engine", super::BY_NAME), window, cx));
        let page = screen.read_with(cx, |screen, _| screen.pages.last().map(|(_, page)| page.clone()).expect("the page"));
        page.update(cx, |page, cx| page.show(shot(400, "pulls"), cx));
        for _ in 0..6 {
            frame(cx);
        }
        let [renders, prs, _, ci, assembled] = counts(&page, cx);
        assert!(renders >= 6, "the page rendered every frame ({renders})");
        assert_eq!((prs, ci), (1, 1), "{renders} renders over the same rows derive them once");
        // #PERF-27: and copy them into the data once (the first render's
        // loading phase, then the rows): a render that changed nothing
        // neither copies nor compares the rows.
        assert!(assembled <= 2, "{renders} renders over the same rows assemble their data once ({assembled})");
        for _ in 0..4 {
            page.update(cx, |_, cx| cx.notify());
            frame(cx);
        }
        let [again, _, _, _, after] = counts(&page, cx);
        assert!(again >= renders + 4, "the page rendered again");
        assert_eq!(after, assembled, "a render with nothing changed assembles nothing");

        // Another tab, a sync draft: the same rows; the Runs tab's tree once.
        tab(&page, "branches", cx);
        frame(cx);
        tab(&page, "runs", cx);
        for _ in 0..4 {
            frame(cx);
        }
        page.update(cx, |page, cx| page.binding.update(cx, |binding, cx| binding.update_state(|state| state["syncUrl"] = json!("https://example.test/x.git"), cx)));
        frame(cx);
        let [_, prs, runs, ci, _] = counts(&page, cx);
        assert_eq!((prs, ci), (1, 1), "a tab switch or a draft reuses the rows");
        assert_eq!(runs, 1, "the Runs tree builds once for its rows (a pinned clock)");

        // New rows: derived again, once.
        page.update(cx, |page, cx| page.show(shot(401, "pulls"), cx));
        for _ in 0..3 {
            frame(cx);
        }
        let [_, prs, _, ci, _] = counts(&page, cx);
        assert_eq!((prs, ci), (2, 2), "new rows derive once more");
        let pulls = page.read_with(cx, |page, _| page.built.as_ref().map(|data| data["pulls"].as_array().map_or(0, Vec::len)));
        assert_eq!(pulls, Some(101), "the open PRs of the new rows show");
    }
}
