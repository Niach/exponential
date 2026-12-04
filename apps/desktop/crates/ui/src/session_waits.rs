//! #EXP-2443 (waits.json): THE "Waiting on" view on the desktop. The rows are
//! resolved LIVE from the synced sessions, PRs and issues
//! ([`domain::waits::waits_view`]), the Dock sheet's body + footer are ONE
//! genUI document ([`domain::waits::waits_surface`]) painted by the IDE's
//! genUI host like the CI run page ([`crate::ci_run::mount`]), and its events
//! land in [`WaitsState::on_action`]'s caller (the session view).

use std::collections::{HashMap, HashSet};

use domain::rows::SessionWatch;
use domain::waits::{WaitIssue, WaitPullRequest, WaitSectionKind, WaitSession, WaitSessionState, WaitWatch, WaitsInput, WaitsView, WAITS};
use eui_gpui::host::ActionEvent;
use eui_gpui::view::SurfaceView;
use gpui::{App, Entity};
use serde_json::Value;
use sync::Store;

/// The host-held state of one session's waits: the optimistic stops, the
/// search, the expanded and toggled sections, the two painted documents.
#[derive(Default)]
pub(crate) struct WaitsState {
    /// Stopped here, not yet gone from the synced row (a refusal brings them back).
    pub stopped: HashSet<String>,
    pub query: String,
    pub expanded: Vec<WaitSectionKind>,
    /// A folded Section's chevron (`waits_toggle`): its open state, over the view's.
    pub toggled: HashMap<WaitSectionKind, bool>,
    pub body: Option<Entity<SurfaceView>>,
    pub footer: Option<Entity<SurfaceView>>,
    pub last_body: Value,
    pub last_footer: Value,
}

/// What a waits document event asks the session view to do.
pub(crate) enum WaitsAction {
    Open(String),
    Stop(Vec<String>),
    /// Search / more / toggle: the state changed, re-render.
    Changed,
    None,
}

/// A field of the event: the action's context first, then the component's payload.
fn field<'a>(event: &'a ActionEvent, key: &str) -> Option<&'a Value> {
    event.context.get(key).or_else(|| event.payload.as_ref().and_then(|payload| payload.get(key)))
}

fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        other => Some(other.to_string()),
    }
}

impl WaitsState {
    /// The view over `watching` minus the optimistic stops.
    pub(crate) fn view(&self, watching: &[SessionWatch], cx: &App) -> Option<WaitsView> {
        let live: Vec<&SessionWatch> = watching.iter().filter(|watch| !self.stopped.contains(&watch.id)).collect();
        let mut input = waits_input(&live, crate::session_data::now_ms(), cx);
        input.query = Some(self.query.clone());
        input.expanded = self.expanded.clone();
        let mut view = domain::waits::waits_view(&input)?;
        if view.folded && self.query.trim().is_empty() {
            for section in view.sections.iter_mut() {
                if let Some(open) = self.toggled.get(&section.kind) {
                    section.open = *open;
                }
            }
        }
        Some(view)
    }

    /// One document event (`WAITS.events`).
    pub(crate) fn on_action(&mut self, event: &ActionEvent, view: Option<&WaitsView>) -> WaitsAction {
        let events = &WAITS.events;
        let id = text(field(event, "id"));
        let name = event.name.as_str();
        if name == events.open {
            return id.map(WaitsAction::Open).unwrap_or(WaitsAction::None);
        }
        if name == events.menu {
            let Some(id) = id else { return WaitsAction::None };
            return match text(field(event, "value")).as_deref() {
                Some("open") => WaitsAction::Open(id),
                Some("stop") => WaitsAction::Stop(vec![id]),
                _ => WaitsAction::None,
            };
        }
        if name == events.search {
            self.query = text(field(event, "value")).unwrap_or_default();
            return WaitsAction::Changed;
        }
        if name == events.more {
            if let Some(kind) = text(field(event, "kind")).as_deref().and_then(WaitSectionKind::parse) {
                if !self.expanded.contains(&kind) {
                    self.expanded.push(kind);
                }
            }
            return WaitsAction::Changed;
        }
        if name == events.toggle {
            if let Some(kind) = text(field(event, "kind")).as_deref().and_then(WaitSectionKind::parse) {
                let current = view.and_then(|view| view.sections.iter().find(|s| s.kind == kind)).map(|s| s.open).unwrap_or(false);
                let open = field(event, "open").and_then(Value::as_bool).unwrap_or(!current);
                self.toggled.insert(kind, open);
            }
            return WaitsAction::Changed;
        }
        if name == events.bulk {
            return match view.and_then(WaitsView::any_bulk) {
                Some(bulk) => WaitsAction::Stop(bulk.ids.clone()),
                None => WaitsAction::None,
            };
        }
        WaitsAction::None
    }
}

/// A session's live state for the waits (waits.json `sessions[].state`).
pub(crate) fn wait_session_state(row: &domain::rows::SessionRow) -> WaitSessionState {
    if row.status.as_deref() == Some("ended") {
        WaitSessionState::Ended
    } else if row.needs_input {
        WaitSessionState::NeedsInput
    } else if row.busy {
        WaitSessionState::Working
    } else {
        WaitSessionState::Idle
    }
}

/// The input over `watching`, the subjects read from the synced collections.
pub(crate) fn waits_input(watching: &[&SessionWatch], now: i64, cx: &App) -> WaitsInput {
    let watches: Vec<WaitWatch> = watching
        .iter()
        .map(|watch| WaitWatch {
            id: watch.id.clone(),
            kind: watch.kind.clone(),
            subject_id: watch.subject_id.clone(),
            label: watch.label.clone(),
            status: None,
            at: watch.at.clone(),
            created_at: watch.created_at.clone(),
        })
        .collect();
    let mut input = WaitsInput { watches, now, ..Default::default() };
    let Some(store) = Store::try_global(cx) else { return input };
    let collections = store.collections();
    let subjects = |kinds: &[&str]| -> Vec<String> {
        let mut ids: Vec<String> = watching
            .iter()
            .filter(|watch| kinds.contains(&watch.kind.as_str()))
            .filter_map(|watch| watch.subject_id.clone())
            .collect();
        ids.sort();
        ids.dedup();
        ids
    };
    for id in subjects(&["session"]) {
        let Some(row) = crate::session_data::session(&id, cx) else { continue };
        let state = wait_session_state(&row);
        // The latest turn's start: what the synced row knows of when it last moved.
        let since = matches!(state, WaitSessionState::Working | WaitSessionState::Idle)
            .then(|| row.last_turn_at.clone().or(row.updated_at.clone()))
            .flatten();
        let mut links = crate::session_data::links_of_session(&id, cx);
        links.sort_by(|a, b| a.sort_order.unwrap_or(0.).total_cmp(&b.sort_order.unwrap_or(0.)));
        let identifier = {
            let issues = collections.issues.read(cx);
            links.iter().find_map(|link| issues.get(&link.issue_id).map(|issue| issue.identifier.clone()))
        };
        let title = crate::session_data::session_title_of(&id, cx)
            .or(row.title.clone())
            .unwrap_or_else(|| WAITS.copy.session.clone());
        input.sessions.push(WaitSession { id, title, identifier, state, since });
    }
    {
        let prs = collections.pull_requests.read(cx);
        for id in subjects(&["pr_checks", "pr_closed"]) {
            let Some(pr) = prs.get(&id) else { continue };
            let checks = match pr.checks_state.as_deref() {
                None | Some("none") => None,
                Some("pending") => Some("running".to_string()),
                Some(other) => Some(other.to_string()),
            };
            input.pull_requests.push(WaitPullRequest {
                id,
                number: pr.number.unwrap_or(0),
                title: pr.title.clone().unwrap_or_default(),
                state: pr.state.clone().unwrap_or_else(|| "open".into()),
                checks,
            });
        }
    }
    for id in subjects(&["issue_status"]) {
        let Some(issue) = collections.issues.read(cx).get(&id).cloned() else { continue };
        let status = crate::queries::resolve_issue_status(cx, &issue);
        input.issues.push(WaitIssue {
            id,
            identifier: issue.identifier.clone(),
            title: issue.title.clone(),
            status: status.name.clone(),
            category: issue.status.as_wire().unwrap_or("backlog").to_string(),
        });
    }
    input
}

/// `16:30` today, else `Dec 5, 09:00`, in the viewer's own time.
pub(crate) fn wait_time_label(at: &str, now: i64) -> Option<String> {
    use chrono::{Local, TimeZone as _};
    let at = chrono::DateTime::parse_from_rfc3339(at).ok()?.with_timezone(&Local);
    let today = Local.timestamp_millis_opt(now).single()?.date_naive();
    Some(if at.date_naive() == today { at.format("%H:%M").to_string() } else { at.format("%b %-d, %H:%M").to_string() })
}

/// The time rows' titles (`times`) of `view`.
pub(crate) fn time_titles(view: &WaitsView, now: i64) -> std::collections::BTreeMap<String, String> {
    view.rows()
        .filter_map(|row| row.at.as_deref().and_then(|at| wait_time_label(at, now)).map(|label| (row.id.clone(), label)))
        .collect()
}

/// A viewer who may not steer the session sees no menu and no bulk stop.
pub(crate) fn read_only(mut tree: Value) -> Value {
    fn strip(node: &mut Value) {
        let Some(object) = node.as_object_mut() else { return };
        if object.get("component").and_then(Value::as_str) == Some("Row") {
            object.remove("slots");
        }
        if object.get("component").and_then(Value::as_str) == Some("Section") {
            if let Some(props) = object.get_mut("props").and_then(Value::as_object_mut) {
                props.remove("actionLabel");
            }
            if let Some(on) = object.get_mut("on").and_then(Value::as_object_mut) {
                on.remove("action");
            }
        }
        if let Some(children) = object.get_mut("children").and_then(Value::as_array_mut) {
            children.iter_mut().for_each(strip);
        }
    }
    strip(&mut tree);
    tree
}

/// Opens a row's target: the session in place, the PR's page, the issue.
pub(crate) fn open_target(view: &WaitsView, watch_id: &str, cx: &mut App) {
    let Some(target) = view.rows().find(|row| row.id == watch_id).and_then(|row| row.target.clone()) else { return };
    match target.kind.as_str() {
        "pr" => {
            let url = Store::try_global(cx).and_then(|store| store.collections().pull_requests.read(cx).get(&target.id).and_then(|pr| pr.url.clone()));
            if let Some(url) = url {
                cx.open_url(&url);
            }
        }
        "session" => crate::navigation::on_active_window(cx, move |window, cx| crate::session_chat::open_session_card(&target.id, window, cx)),
        _ => crate::navigation::on_active_window(cx, move |window, cx| crate::description_editor::open_issue_pill(target.id.clone(), window, cx)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_drops_menus_and_the_bulk_action() {
        let tree = serde_json::json!({"id": "waits", "component": "Stack", "children": [
            {"id": "s", "component": "Section", "props": {"title": "Sessions", "actionLabel": "Stop idle (1)"}, "on": {"action": {}, "change": {}}, "children": [
                {"id": "r", "component": "Row", "props": {"title": "x"}, "slots": {"trailing": {}}}
            ]}
        ]});
        let out = read_only(tree);
        let section = &out["children"][0];
        assert!(section["props"].get("actionLabel").is_none());
        assert!(section["on"].get("action").is_none());
        assert!(section["on"].get("change").is_some());
        assert!(section["children"][0].get("slots").is_none());
    }

    #[test]
    fn a_time_today_reads_as_its_clock() {
        let now = chrono::Local::now();
        let label = wait_time_label(&now.to_rfc3339(), now.timestamp_millis()).unwrap();
        assert_eq!(label, now.format("%H:%M").to_string());
    }
}
