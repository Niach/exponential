//! #EDE-363: an issue as eDE's shell draws it: the page `issue:<identifier>`
//! of [`crate::ede_docs`]. The app's issue view ([`crate::issue_detail`]) is
//! a gpui view, not a genUI document, so the holder builds the same screen
//! from the catalogue over the same reads and writes:
//!
//! * the header: the mono identifier over the title (an `Input`; a commit
//!   = `issues.update {title}`, newlines folded like the app's);
//! * the properties: THE property Selects as pills (status, priority,
//!   assignee, labels: the header's builders; a pick writes as the
//!   header's does, a label as `issueLabels.add/remove`);
//! * the description (`Markdown`; Edit = a `Textarea`, Save writes it);
//! * the sub-issues and relation bands (`relations_view`), each THE Row;
//! * the sessions on the issue (`roots_of_issue`; a press = the shell's chat
//!   window on that root, `go chat:<root>`);
//! * the pull requests (`pull_requests_of_issue`): a Row each, its checks
//!   and, folded open, its files as genUI `Diff`s (`pullRequests.files`,
//!   fetched once per open);
//! * the activity: the comments (author, relative time, `Markdown` body;
//!   replies indented) and THE `Composer` (Send = `comments.create`).
//!
//! The typed text stays the shell's: `title`, `description` and `comment`
//! are seeded data keys (`seeds`), sent again only when the holder moves
//! them (a save, a remote change while nobody types, a send).
//!
//! Events: `pick {slot}`, `edit`, `save`, `cancel`, `submit`, `open {key}`,
//! `pr {id}`, and the inputs `title` / `description` / `comment`.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use api::bus::DocEvent;
use domain::IssuePriority;
use gpui::{App, Entity};
use serde_json::{json, Value};
use sync::Store;

/// The page keys' prefix.
pub(crate) const PREFIX: &str = "issue:";

const SURFACE_ID: &str = "ede-issue";

/// The lines a file's diff shows before it scrolls.
const DIFF_LINES: u32 = 24;

/// The Composer's node id (its input events carry it as their name).
const COMMENT_FIELD: &str = "issue_comment";

pub(crate) fn is_issue_page(key: &str) -> bool {
    key.strip_prefix(PREFIX).is_some_and(|id| !id.is_empty())
}

/// A typed field and the seq the shell's view last took from the holder.
#[derive(Default)]
struct Field {
    text: String,
    /// Typed since the last seed (a remote change does not overwrite it).
    dirty: bool,
    seed: u64,
}

impl Field {
    /// The holder's text replaces the typed one (`force`: a save or send).
    fn seed(&mut self, text: &str, force: bool) {
        if (force || !self.dirty) && (self.text != text || force) {
            self.text = text.to_string();
            self.dirty = false;
            self.seed += 1;
        }
    }

    fn typed(&mut self, text: String) {
        self.dirty = true;
        self.text = text;
    }
}

/// A pull request's files as fetched.
enum Files {
    Loading,
    /// With the commit they are of.
    Ready(Vec<domain::diff::DiffFile>, Option<String>),
    Failed(String),
}

#[derive(Default)]
struct State {
    title: Field,
    description: Field,
    comment: Field,
    editing: bool,
    /// The issue's title and description as last seeded (a remote change
    /// moves them).
    seen: Option<(String, String)>,
    /// The title last written (cleared once the store shows another one).
    title_sent: Option<String>,
    sending: bool,
    open_prs: HashSet<String>,
    files: HashMap<String, Files>,
}

struct IssuePage {
    identifier: String,
    state: Rc<RefCell<State>>,
    go: crate::ede_docs::Go,
    changed: crate::ede_docs::Changed,
    _watch: Option<Entity<crate::ede_board::Watch>>,
    _heads: gpui::Subscription,
}

pub(crate) fn open(key: &str, go: crate::ede_docs::Go, changed: crate::ede_docs::Changed, cx: &mut App) -> Option<Box<dyn crate::ede_docs::DocPage>> {
    let identifier = key.strip_prefix(PREFIX).filter(|id| !id.is_empty())?.to_string();
    let watch = crate::ede_board::watch(changed.clone(), cx);
    let state: Rc<RefCell<State>> = Rc::default();
    // An approval was refused on a newer commit, or another view showed
    // another one: the shown files load again.
    let heads = crate::seen_head::heads(cx);
    let subscription = {
        let (state, changed) = (state.clone(), changed.clone());
        cx.subscribe(&heads, move |_, event: &crate::seen_head::Changed, cx| {
            let id = &event.pull_request_id;
            let old = match state.borrow().files.get(id) {
                Some(Files::Ready(_, head_sha)) => crate::seen_head::is_old(event.change, id, head_sha.as_deref(), false, cx),
                Some(Files::Failed(_)) => crate::seen_head::is_old(event.change, id, None, true, cx),
                Some(Files::Loading) => crate::seen_head::is_old(event.change, id, None, false, cx),
                None => false,
            };
            if !old {
                return;
            }
            state.borrow_mut().files.remove(id);
            if state.borrow().open_prs.contains(id) {
                load_files(id.clone(), false, state.clone(), changed.clone(), cx);
            }
        })
    };
    Some(Box::new(IssuePage { identifier, state, go, changed, _watch: watch, _heads: subscription }))
}

/// The issue of `identifier` (case as typed in a link; the row id too).
fn issue_of(identifier: &str, cx: &App) -> Option<domain::rows::Issue> {
    crate::entity_preview::find_issue(identifier, cx).or_else(|| {
        let store = Store::try_global(cx)?;
        let wanted = identifier.to_ascii_uppercase();
        store.collections().issues.read(cx).iter().find(|issue| issue.identifier.eq_ignore_ascii_case(&wanted)).map(|issue| issue.clone())
    })
}

/// What a press opens: its key (`chat:<root>`), or an issue row's
/// identifier (ede_board::issue_row: a sub-issue, the parent, a relation).
fn open_key(context: &Value) -> Option<String> {
    match (context["key"].as_str().filter(|key| !key.is_empty()), context["identifier"].as_str().filter(|id| !id.is_empty())) {
        (Some(key), _) => Some(key.to_string()),
        (None, Some(identifier)) => Some(format!("{PREFIX}{identifier}")),
        _ => None,
    }
}

/// The app's title rule: newlines are spaces, trimmed.
fn normalize_title(text: &str) -> String {
    text.replace(['\r', '\n'], " ").trim().to_string()
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or_default()
}

/// One property Select of the header: a `button` trigger, the picked
/// option's glyph before its text as in the app's header (the `pill`
/// trigger is the branch picker's, in the code font without a glyph).
fn pill(slot: &str, mut props: Value) -> Value {
    props["triggerVariant"] = json!("button");
    props["name"] = json!(format!("issue-{slot}"));
    json!({"id": format!("prop_{slot}"), "component": "Select", "props": props, "on": {"change": {"event": {"name": "pick", "context": {"slot": slot}}}}})
}

fn section(id: &str, title: &str, count: Option<usize>, icon: Option<&str>, children: Vec<Value>) -> Value {
    let mut props = json!({"title": title});
    if let Some(count) = count {
        props["count"] = json!(count);
    }
    if let Some(icon) = icon {
        props["icon"] = json!(icon);
    }
    json!({"id": id, "component": "Section", "props": props, "children": children})
}

fn text(id: &str, text: &str, variant: &str) -> Value {
    json!({"id": id, "component": "Text", "props": {"text": text, "variant": variant}})
}

/// A relations view row as THE issue Row (its own issue's labels left out:
/// the band is about the link).
fn relation_row(id: &str, row: &domain::relations_view::RelationsViewRow, cx: &App) -> Option<Value> {
    let issue = Store::try_global(cx)?.collections().issues.read(cx).get(&row.id).map(|issue| issue.clone())?;
    Some(crate::ede_board::issue_row(id, &issue, &[], 0, cx))
}

/// A session's state glyph (the session tree's words).
fn session_glyph(state: domain::session_tree::SessionState) -> &'static str {
    use domain::session_tree::SessionState;
    match state {
        SessionState::Working => "ci-running",
        SessionState::NeedsYou => "nav-needs-you",
        SessionState::Idle => "nav-chats",
        SessionState::Done => "status-done",
    }
}

fn pr_glyph(pull: &domain::rows::PullRequestRow) -> &'static str {
    match pull.state.as_deref() {
        Some("merged") => "pr-merged",
        Some("closed") => "pr-closed",
        _ => "pr-open",
    }
}

fn check_glyph(check: &domain::rows::PullRequestCheckRow) -> &'static str {
    match (check.status.as_str(), check.conclusion.as_deref()) {
        ("completed", Some("success")) => "ci-passed",
        ("completed", Some("skipped" | "neutral")) => "ci-skipped",
        ("completed", _) => "ci-failed",
        ("in_progress", _) => "ci-running",
        _ => "ci-queued",
    }
}

impl IssuePage {
    fn document(&self, cx: &mut App) -> Value {
        let Some(issue) = issue_of(&self.identifier, cx) else {
            let synced = Store::try_global(cx).is_some_and(|store| store.collections().issues.read(cx).is_ready());
            return if synced { crate::ede_board::not_found("ede-issue", "ui-issue", "Issue not found") } else { Value::Null };
        };
        let Some(store) = Store::try_global(cx) else { return Value::Null };
        let collections = store.collections().clone();
        let team_id = crate::queries::issue_team_id(cx, &issue.id).unwrap_or_default();
        let board = collections.boards.read(cx).get(&issue.board_id).cloned();
        let mut state = self.state.borrow_mut();
        // The holder's text moves the shell's while nobody types there.
        let now = (issue.title.clone(), issue.description.clone().unwrap_or_default());
        if state.seen.as_ref() != Some(&now) {
            if state.seen.as_ref().is_some_and(|seen| seen.0 != now.0) {
                state.title_sent = None;
            }
            state.title.seed(&now.0, false);
            if !state.editing {
                state.description.seed(&now.1, false);
            }
            state.seen = Some(now.clone());
        }

        // -- header ------------------------------------------------------
        let crumb = match &board {
            Some(board) => format!("{} · {}", issue.identifier, board.name),
            None => issue.identifier.clone(),
        };
        // The title reads as the page's heading; Edit makes it a field
        // (with the description), Enter or Save writes it.
        let title = if state.editing {
            json!({"id": "issue_title", "component": "Input", "props": {"name": "title", "variant": "bare", "placeholder": "Issue title", "value": {"@path": "/title"}}})
        } else {
            text("issue_title", &issue.title, "title")
        };
        let header = json!({
            "id": "issue_head",
            "component": "Stack",
            "props": {"direction": "vertical", "gap": "xs", "align": "stretch"},
            "children": [text("issue_crumb", &crumb, "caption"), title],
        });

        // -- properties --------------------------------------------------
        let resolved = crate::queries::resolve_issue_status(cx, &issue);
        let statuses = if team_id.is_empty() { domain::statuses::default_resolved_statuses() } else { crate::queries::team_status_options(cx, &team_id) };
        let offered: Vec<domain::statuses::ResolvedStatus> = crate::pickers::status_menu_options(&statuses, crate::pickers::StatusMenuScope::Assignable).into_iter().cloned().collect();
        let mut pills = vec![
            pill("status", domain::issue_property_select::status_select_props(&crate::property_select::status_rows(&offered), Some(&resolved.group_key), false, None)),
            pill("priority", domain::issue_property_select::priority_select_props(issue.priority.as_wire(), None)),
        ];
        if !team_id.is_empty() {
            let users = crate::queries::team_users(cx, &team_id);
            let agents = crate::queries::team_agents(cx, &team_id);
            pills.push(pill("assignee", crate::issue_draft::assignee_props(&users, &agents, issue.assignee_id.as_deref(), issue.assignee_agent_id.as_deref())));
            let labels = crate::queries::team_labels(cx, &team_id);
            pills.push(pill("labels", crate::issue_draft::labels_props(&labels, &label_ids(&issue.id, cx))));
        }
        let properties = json!({"id": "issue_props", "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "wrap": true, "align": "center"}, "children": pills});

        // -- description -------------------------------------------------
        let description = if state.editing {
            json!({
                "id": "issue_description",
                "component": "Stack",
                "props": {"direction": "vertical", "gap": "sm", "align": "stretch"},
                "children": [
                    {"id": "issue_description_field", "component": "Textarea", "props": {"name": "description", "autosize": true, "rows": 6, "placeholder": "Add a description…", "value": {"@path": "/description"}}},
                    {"id": "issue_description_actions", "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "justify": "end"}, "children": [
                        {"id": "issue_description_cancel", "component": "Button", "props": {"label": "Cancel", "variant": "ghost", "size": "sm"}, "on": {"press": {"event": {"name": "cancel"}}}},
                        {"id": "issue_description_save", "component": "Button", "props": {"label": "Save", "size": "sm"}, "on": {"press": {"event": {"name": "save"}}}},
                    ]},
                ],
            })
        } else {
            let body = issue.description.as_deref().filter(|d| !d.trim().is_empty());
            let shown = match body {
                Some(body) => json!({"id": "issue_description_text", "component": "Markdown", "props": {"text": body}}),
                None => text("issue_description_text", "Add a description…", "muted"),
            };
            json!({
                "id": "issue_description",
                "component": "Stack",
                "props": {"direction": "vertical", "gap": "xs", "align": "stretch"},
                "children": [
                    shown,
                    {"id": "issue_description_edit", "component": "Stack", "props": {"direction": "horizontal", "justify": "start"}, "children": [
                        {"id": "issue_description_edit_button", "component": "Button", "props": {"label": "Edit", "icon": "ui-edit", "variant": "ghost", "size": "sm"}, "on": {"press": {"event": {"name": "edit"}}}},
                    ]},
                ],
            })
        };

        let mut children = vec![header, properties, description];

        // -- sub-issues and relations ------------------------------------
        let relations = crate::issue_relations::relations_view(&issue, cx);
        if let Some(parent) = &relations.parent {
            if let Some(row) = relation_row("issue_parent_row", parent, cx) {
                children.push(section("issue_parent", domain::relations_view::copy::SUB_ISSUE_OF, None, Some("relation-parent"), vec![row]));
            }
        }
        if !relations.sub_issues.rows.is_empty() {
            let rows: Vec<Value> = relations.sub_issues.rows.iter().filter_map(|row| relation_row(&format!("sub_{}", row.id), row, cx)).collect();
            let mut node = section("issue_subs", domain::relations_view::copy::SUB_ISSUES, None, Some("relation-sub-issue"), rows);
            if let Some(progress) = &relations.sub_issues.progress {
                node["props"]["caption"] = json!(progress);
            }
            children.push(node);
        }
        for band in &relations.bands {
            let key = format!("{:?}", band.key).to_lowercase();
            let rows: Vec<Value> = band.rows.iter().filter_map(|row| relation_row(&format!("rel_{key}_{}", row.id), row, cx)).collect();
            if !rows.is_empty() {
                children.push(section(&format!("issue_rel_{key}"), &band.title, Some(band.count), Some("relation-section"), rows));
            }
        }

        // -- sessions ----------------------------------------------------
        let roots = crate::session_data::roots_of_issue(&issue.id, cx);
        if !roots.is_empty() {
            let now = now_secs();
            let rows: Vec<Value> = roots
                .iter()
                .map(|root| {
                    let title = crate::session_data::session_title_of(&root.id, cx).or_else(|| root.title.clone()).unwrap_or_else(|| "Session".into());
                    let state = domain::session_tree::session_state(root);
                    let mut props = json!({"title": title, "icon": session_glyph(state), "pressable": true});
                    if let Some(at) = root.updated_at.as_deref().or(root.created_at.as_deref()) {
                        props["meta"] = json!(crate::comments::relative_time(at, now));
                    }
                    json!({"id": format!("session_{}", root.id), "component": "Row", "props": props, "on": {"press": {"event": {"name": "open", "context": {"key": format!("{}{}", crate::ede_chat::CHAT_PREFIX, root.id)}}}}})
                })
                .collect();
            children.push(section("issue_sessions", "Sessions", Some(roots.len()), Some("nav-chats"), rows));
        }

        // -- pull requests -----------------------------------------------
        let pulls = crate::session_data::pull_requests_of_issue(&issue.id, cx);
        if !pulls.is_empty() {
            let rows: Vec<Value> = pulls.iter().map(|pull| pr_row(pull, &state, cx)).collect();
            children.push(section("issue_prs", "Pull requests", Some(pulls.len()), Some("pr-open"), rows));
        }

        // -- activity ----------------------------------------------------
        let comments: Vec<domain::rows::Comment> = collections.comments.read(cx).iter().filter(|c| c.issue_id == issue.id).map(|c| c.clone()).collect();
        let mut sorted = comments;
        sorted.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        let count = sorted.len();
        let nested = crate::timeline::nest_comments(sorted);
        let now = now_secs();
        let mut activity = Vec::new();
        for comment in &nested.top_level {
            activity.push(comment_node(comment, false, now, cx));
            for reply in nested.replies_by_parent.get(&comment.id).into_iter().flatten() {
                activity.push(comment_node(reply, true, now, cx));
            }
        }
        let mut field = json!({
            "id": COMMENT_FIELD,
            "component": "Composer",
            "props": {"placeholder": "Leave a comment…", "value": {"@path": "/comment"}, "busy": state.sending},
            "on": {"submit": {"event": {"name": "submit"}}, "change": {"event": {"name": "text", "context": {"text": {"@path": "/comment"}}}}},
        });
        field["props"]["submitLabel"] = json!("Comment");
        activity.push(field);
        activity.insert(0, text("issue_activity_title", &format!("Activity ({count})"), "label"));
        children.push(json!({
            "id": "issue_activity",
            "component": "Stack",
            "props": {"direction": "vertical", "gap": "md", "align": "stretch"},
            "children": activity,
        }));

        let root = json!({
            "id": "issue_root",
            "component": "Box",
            "style": {"display": "flex", "flexDirection": "column", "gap": "$spacing.lg", "padding": "$spacing.lg"},
            "children": children,
        });
        json!({
            "surfaceId": SURFACE_ID,
            "root": root,
            "data": {"title": state.title.text, "description": state.description.text, "comment": state.comment.text},
            "seeds": {"title": state.title.seed, "description": state.description.seed, "comment": state.comment.seed},
            "title": format!("{} {}", issue.identifier, issue.title),
            "identifier": issue.identifier,
            "teamId": team_id,
        })
    }

    fn act(&self, name: &str, context: &Value, payload: &Option<Value>, cx: &mut App) -> Result<(), String> {
        match name {
            "pick" => {
                let slot = context["slot"].as_str().ok_or("no slot")?.to_string();
                let value = crate::ede_composer::picked(payload, context).ok_or("no value")?;
                self.pick(&slot, &value, cx)
            }
            "edit" => {
                let mut state = self.state.borrow_mut();
                state.editing = true;
                let (title, description) = state.seen.clone().unwrap_or_default();
                state.title.seed(&title, true);
                state.description.seed(&description, true);
                Ok(())
            }
            "cancel" => {
                let mut state = self.state.borrow_mut();
                state.editing = false;
                let title = state.seen.clone().map(|(title, _)| title).unwrap_or_default();
                state.title.seed(&title, true);
                Ok(())
            }
            "save" => {
                self.save_title(cx)?;
                self.save_description(cx)
            }
            "text" => {
                let text = context["text"].as_str().unwrap_or_default().to_string();
                self.state.borrow_mut().comment.typed(text);
                Ok(())
            }
            "submit" => self.post_comment(cx),
            "open" => {
                let key = open_key(context).ok_or("nothing to open")?;
                (self.go)(key, cx);
                Ok(())
            }
            "pr" => {
                let id = context["id"].as_str().ok_or("no pull request")?.to_string();
                self.toggle_pr(id, cx);
                Ok(())
            }
            other => Err(format!("no issue action {other}")),
        }
    }

    fn input(&self, name: &str, value: &Value, commit: bool, cx: &mut App) -> Result<(), String> {
        let text = value.as_str().unwrap_or_default().to_string();
        match name {
            "title" => {
                self.state.borrow_mut().title.typed(text.clone());
                if commit {
                    self.save_title(cx)?;
                }
            }
            "description" => self.state.borrow_mut().description.typed(text),
            name if name == COMMENT_FIELD || name == "comment" => self.state.borrow_mut().comment.typed(text),
            _ => {}
        }
        Ok(())
    }

    fn issue(&self, cx: &App) -> Result<domain::rows::Issue, String> {
        issue_of(&self.identifier, cx).ok_or_else(|| format!("no issue {}", self.identifier))
    }

    /// The write, its failure the app's toast (the shell shows it).
    fn update(&self, input: api::issues::IssuesUpdateInput, cx: &mut App) {
        let changed = self.changed.clone();
        crate::issue_header::spawn_issue_update_then(cx, input, move |result, cx| {
            if let Err(err) = result {
                crate::action_error::failed_action("update", "the issue", Some(err), cx);
            }
            changed(cx);
        });
    }

    fn pick(&self, slot: &str, value: &str, cx: &mut App) -> Result<(), String> {
        let issue = self.issue(cx)?;
        let team_id = crate::queries::issue_team_id(cx, &issue.id).unwrap_or_default();
        let mut input = api::issues::IssuesUpdateInput::new(issue.id.clone());
        match slot {
            "status" => {
                let statuses = crate::queries::team_status_options(cx, &team_id);
                let offered = crate::pickers::status_menu_options(&statuses, crate::pickers::StatusMenuScope::Assignable);
                let status = offered.into_iter().find(|status| status.group_key == value).ok_or("no such status")?;
                crate::pickers::StatusPick::from_resolved(status).apply_to_update(&mut input);
            }
            "priority" => {
                let priority = IssuePriority::from_wire(value);
                if priority == IssuePriority::Unknown {
                    return Err("no such priority".into());
                }
                input.priority = Some(priority);
            }
            "assignee" => {
                let value = (value != crate::issue_draft::UNASSIGNED_OPTION).then_some(value);
                input = input.assign(&crate::picker::assignee_picker::assignee_from_value(value));
            }
            "labels" => {
                let known: HashSet<String> = crate::queries::team_labels(cx, &team_id).into_iter().map(|label| label.id).collect();
                let wanted: HashSet<String> = value.split(',').filter(|id| known.contains(*id)).map(str::to_string).collect();
                let had: HashSet<String> = label_ids(&issue.id, cx).into_iter().collect();
                for id in wanted.symmetric_difference(&had) {
                    crate::issue_header::toggle_label(cx, issue.id.clone(), id.clone(), had.contains(id));
                }
                return Ok(());
            }
            other => return Err(format!("no property {other}")),
        }
        self.update(input, cx);
        Ok(())
    }

    fn save_title(&self, cx: &mut App) -> Result<(), String> {
        let issue = self.issue(cx)?;
        let title = normalize_title(&self.state.borrow().title.text);
        // The blur's commit wrote it already: Save's own commit is no
        // second write while the store still shows the old title.
        if self.state.borrow().title_sent.as_deref() == Some(title.as_str()) {
            return Ok(());
        }
        if title.is_empty() || title == issue.title {
            // Nothing to write: the title goes back to the issue's.
            self.state.borrow_mut().title.seed(&issue.title, true);
            return Ok(());
        }
        {
            let mut state = self.state.borrow_mut();
            state.title.dirty = false;
            state.title_sent = Some(title.clone());
        }
        let mut input = api::issues::IssuesUpdateInput::new(issue.id);
        input.title = Some(title);
        self.update(input, cx);
        Ok(())
    }

    fn save_description(&self, cx: &mut App) -> Result<(), String> {
        let issue = self.issue(cx)?;
        let text = self.state.borrow().description.text.trim().to_string();
        {
            let mut state = self.state.borrow_mut();
            state.editing = false;
            state.description.dirty = false;
        }
        if text == issue.description.as_deref().unwrap_or_default().trim() {
            return Ok(());
        }
        let mut input = api::issues::IssuesUpdateInput::new(issue.id);
        input.description = if text.is_empty() { api::Patch::Null } else { api::Patch::Set(text) };
        self.update(input, cx);
        Ok(())
    }

    fn post_comment(&self, cx: &mut App) -> Result<(), String> {
        let issue = self.issue(cx)?;
        let body = self.state.borrow().comment.text.trim().to_string();
        if body.is_empty() || self.state.borrow().sending {
            return Ok(());
        }
        let Some(trpc) = crate::queries::trpc_client(cx) else { return Err("signed out".into()) };
        self.state.borrow_mut().sending = true;
        let (state, changed) = (self.state.clone(), self.changed.clone());
        cx.spawn(async move |cx| {
            let issue_id = issue.id.clone();
            let posted = cx.background_executor().spawn(async move { api::comments::comments_create(&trpc, &issue_id, &body, None, None, None).map(|_| ()).map_err(|err| err.to_string()) }).await;
            let _ = cx.update(|cx| {
                {
                    let mut state = state.borrow_mut();
                    state.sending = false;
                    if posted.is_ok() {
                        state.comment.seed("", true);
                    }
                }
                if let Err(err) = posted {
                    crate::action_error::failed_action("post", "the comment", Some(err), cx);
                }
                changed(cx);
            });
        })
        .detach();
        Ok(())
    }

    /// A pull request's row folds open (its files fetched once) or shut.
    fn toggle_pr(&self, id: String, cx: &mut App) {
        let fetch = {
            let mut state = self.state.borrow_mut();
            if !state.open_prs.remove(&id) {
                state.open_prs.insert(id.clone());
            }
            let open = state.open_prs.contains(&id);
            open && !matches!(state.files.get(&id), Some(Files::Ready(..) | Files::Loading))
        };
        if fetch {
            load_files(id, true, self.state.clone(), self.changed.clone(), cx);
            return;
        }
        // Unfolded again: its files are on screen.
        let head_sha = match self.state.borrow().files.get(&id) {
            Some(Files::Ready(_, head_sha)) if self.state.borrow().open_prs.contains(&id) => head_sha.clone(),
            _ => return,
        };
        crate::seen_head::shown(&id, head_sha.as_deref(), cx);
    }
}

/// The files of the pull request `id`, and the commit they are of (what an
/// approval names, [`crate::seen_head`]). `asked` = a person just unfolded the
/// row, so the files count as looked at; the page outlives its window, so a
/// load by itself never does.
fn load_files(id: String, asked: bool, state: Rc<RefCell<State>>, changed: crate::ede_docs::Changed, cx: &mut App) {
    state.borrow_mut().files.insert(id.clone(), Files::Loading);
    let Some(trpc) = crate::queries::trpc_client(cx) else {
        state.borrow_mut().files.insert(id, Files::Failed("Signed out".into()));
        return;
    };
    cx.spawn(async move |cx| {
        let pr = id.clone();
        let read = cx.background_executor().spawn(async move { api::sessions::pr_files(&trpc, &pr).map_err(|err| err.to_string()) }).await;
        let _ = cx.update(|cx| {
            let files = match read {
                Ok(answer) => {
                    let head_sha = answer.head_sha.as_deref();
                    crate::seen_head::loaded(&id, head_sha, answer.files.len(), cx);
                    if asked && state.borrow().open_prs.contains(&id) {
                        crate::seen_head::shown(&id, head_sha, cx);
                    }
                    Files::Ready(crate::pr_diff::diff_files(&answer.files), answer.head_sha)
                }
                Err(err) => Files::Failed(err),
            };
            state.borrow_mut().files.insert(id, files);
            changed(cx);
        });
    })
    .detach();
}

/// The issue's label ids.
fn label_ids(issue_id: &str, cx: &App) -> Vec<String> {
    Store::try_global(cx).map(|store| store.collections().issue_labels.read(cx).iter().filter(|link| link.issue_id == issue_id).map(|link| link.label_id.clone()).collect()).unwrap_or_default()
}

/// One pull request: its Row (`#N title`, its state), folded open its checks
/// and its files as `Diff`s.
fn pr_row(pull: &domain::rows::PullRequestRow, state: &State, cx: &App) -> Value {
    let id = format!("pr_{}", pull.id);
    let title = match pull.number {
        Some(number) => format!("#{number} {}", pull.title.clone().unwrap_or_default()),
        None => pull.title.clone().unwrap_or_default(),
    };
    let open = state.open_prs.contains(&pull.id);
    let mut props = json!({"title": title, "icon": pr_glyph(pull), "pressable": true, "open": open});
    if let Some(state) = &pull.state {
        props["meta"] = json!(state);
    }
    if let (Some(base), Some(head)) = (&pull.base, &pull.head) {
        props["subtitle"] = json!(format!("{head} → {base}"));
    }
    let mut children = Vec::new();
    if open {
        for check in crate::pr_checks::checks_of(&pull.id, cx) {
            let mut check_props = json!({"title": check.name, "icon": check_glyph(&check), "density": "compact"});
            if let Some(conclusion) = &check.conclusion {
                check_props["meta"] = json!(conclusion);
            }
            children.push(json!({"id": format!("{id}_check_{}", check.id), "component": "Row", "props": check_props}));
        }
        match state.files.get(&pull.id) {
            Some(Files::Ready(files, _)) => {
                for (n, file) in files.iter().enumerate() {
                    children.push(crate::ede_diff::file_node(&format!("{id}_file_{n}"), file, Some(DIFF_LINES), false));
                }
                if files.is_empty() {
                    children.push(text(&format!("{id}_nofiles"), "No changed files", "muted"));
                }
            }
            Some(Files::Failed(why)) => children.push(text(&format!("{id}_failed"), &format!("Couldn't load the changes: {why}"), "muted")),
            Some(Files::Loading) | None => children.push(json!({"id": format!("{id}_loading"), "component": "Skeleton", "props": {"rows": 3}})),
        }
    }
    let mut node = json!({"id": id, "component": "Row", "props": props, "on": {"press": {"event": {"name": "pr", "context": {"id": pull.id}}}}});
    if !children.is_empty() {
        node["children"] = Value::Array(children);
    }
    node
}

/// One comment: its author (an Avatar, the name) and relative time over the
/// body; a reply indented.
fn comment_node(comment: &domain::rows::Comment, reply: bool, now: i64, cx: &App) -> Value {
    let id = format!("comment_{}", comment.id);
    let user = comment.author_id.as_deref().and_then(|uid| Store::try_global(cx).and_then(|store| store.collections().users.read(cx).get(uid).cloned()));
    let agent = comment.author_agent_id.as_deref().and_then(|aid| crate::queries::agent_actor(cx, aid));
    let author = match (&agent, &user) {
        (Some(agent), _) => agent.name.clone(),
        (None, Some(user)) => crate::comments::author_label(Some(user)),
        (None, None) => crate::comments::via_app_name(comment, cx).unwrap_or_else(|| crate::comments::author_label(None)),
    };
    let leading = match (&agent, &user) {
        (None, Some(user)) => crate::ede_board::avatar_node(&format!("{id}_avatar"), user),
        (Some(agent), _) => json!({"id": format!("{id}_avatar"), "component": "Icon", "props": {"name": crate::icons::agent_icon_name(agent.icon.as_deref()), "size": "sm"}}),
        _ => json!({"id": format!("{id}_avatar"), "component": "Avatar", "props": {"name": author, "size": "sm"}}),
    };
    let mut head = json!({"title": author, "density": "compact"});
    if let Some(at) = comment.created_at.as_deref() {
        head["meta"] = json!(crate::comments::relative_time(at, now));
    }
    let body = comment.body.clone().unwrap_or_default();
    json!({
        "id": id,
        "component": "Box",
        "style": {"display": "flex", "flexDirection": "column", "gap": "$spacing.xs", "paddingLeft": if reply { "$spacing.xl" } else { "0" }},
        "children": [
            {"id": format!("{id}_head"), "component": "Row", "props": head, "slots": {"leading": leading}},
            {"id": format!("{id}_body"), "component": "Markdown", "props": {"text": body}},
        ],
    })
}

impl crate::ede_docs::DocPage for IssuePage {
    fn doc(&self, cx: &mut App) -> Value {
        if crate::queries::active_account(cx).is_none() {
            return Value::Null;
        }
        self.document(cx)
    }

    fn event(&self, event: DocEvent, cx: &mut App) -> Result<(), String> {
        match event {
            DocEvent::Input { name, value, commit, .. } => self.input(&name, &value, commit, cx),
            DocEvent::Action { name, context, payload, .. } => self.act(&name, &context, &payload, cx),
        }
    }
}

/// #EDE-363: the page's document with no session (the goldens' demo pages,
/// `cargo test -p ui ede_demo_docs -- --ignored`).
pub(crate) fn demo_doc(identifier: &str, cx: &mut App) -> Value {
    let page = IssuePage { identifier: identifier.to_string(), state: Rc::default(), go: Rc::new(|_, _| {}), changed: Rc::new(|_| {}), _watch: None, _heads: gpui::Subscription::new(|| {}) };
    page.document(cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_named_issue_is_a_page() {
        assert!(is_issue_page("issue:EXP-12"));
        assert!(!is_issue_page("issue:"));
        assert!(!is_issue_page("board:b1"));
    }

    /// #509's read: a sub-issue row's press sent only its identifier.
    #[test]
    fn a_row_opens_its_issue() {
        assert_eq!(open_key(&json!({"identifier": "APP-21"})).as_deref(), Some("issue:APP-21"));
        assert_eq!(open_key(&json!({"key": "chat:s1"})).as_deref(), Some("chat:s1"));
        assert_eq!(open_key(&json!({})), None);
    }

    #[test]
    fn a_title_is_one_trimmed_line() {
        assert_eq!(normalize_title("  Fix\nthe crash \r\n"), "Fix the crash");
    }

    #[test]
    fn a_typed_field_keeps_its_text_until_forced() {
        let mut field = Field::default();
        field.seed("Old", false);
        assert_eq!((field.text.as_str(), field.seed), ("Old", 1));
        field.typed("Mine".into());
        field.seed("Remote", false);
        assert_eq!((field.text.as_str(), field.seed), ("Mine", 1), "typing wins over a remote change");
        field.seed("Saved", true);
        assert_eq!((field.text.as_str(), field.seed, field.dirty), ("Saved", 2, false));
        field.seed("Saved", false);
        assert_eq!(field.seed, 2, "the same text is no new seed");
    }

    #[test]
    fn checks_and_pulls_wear_their_state() {
        let check = |status: &str, conclusion: Option<&str>| domain::rows::PullRequestCheckRow { status: status.into(), conclusion: conclusion.map(String::from), ..serde_json::from_value(json!({"id": "c", "pull_request_id": "p", "name": "gate", "status": "queued", "required": false})).expect("a check") };
        assert_eq!(check_glyph(&check("completed", Some("success"))), "ci-passed");
        assert_eq!(check_glyph(&check("completed", Some("failure"))), "ci-failed");
        assert_eq!(check_glyph(&check("in_progress", None)), "ci-running");
        assert_eq!(check_glyph(&check("queued", None)), "ci-queued");
    }
}
