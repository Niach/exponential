//! #EDE-363: a board as eDE's shell draws it: the page `board:<id>` of
//! [`crate::ede_docs`]. The app's board ([`crate::board`]) is a gpui view
//! (the tabs over [`crate::issue_list`]), not a genUI document, so the
//! holder builds the same screen from the catalogue over the same reads:
//! the pill Tabs All issues · My issues N (`shell.boardChips`, a muted
//! count), one collapsible Section per status (`queries::board_board`: the
//! team's order, empty groups hidden; its glyph, name and count) and THE
//! Row per issue (the status glyph, the mono identifier, the title; its
//! labels and assignee at the end). A row's press asks the shell to open the
//! issue (`go issue:<identifier>`: its own window).
//!
//! Events: `tab {value}`, `fold {status}` (a Section's header), `open
//! {identifier}` (a row).

use std::{cell::RefCell, collections::HashSet, rc::Rc};

use api::bus::DocEvent;
use domain::chats::CHATS;
use gpui::{App, AppContext as _, Context, Entity, Subscription};
use serde_json::{json, Value};
use sync::Store;

/// The page keys' prefix.
pub(crate) const PREFIX: &str = "board:";

const SURFACE_ID: &str = "ede-board";

/// The tabs (`shell.boardChips`, less Drafts: a page of its own).
const ALL: &str = "all";
const MINE: &str = "mine";

pub(crate) fn is_board_page(key: &str) -> bool {
    key.strip_prefix(PREFIX).is_some_and(|id| !id.is_empty())
}

#[derive(Default)]
struct State {
    tab: Option<String>,
    /// Status groups folded this session (group keys).
    folded: HashSet<String>,
}

struct BoardPage {
    board_id: String,
    state: Rc<RefCell<State>>,
    go: crate::ede_docs::Go,
    _watch: Option<Entity<Watch>>,
}

pub(crate) struct Watch {
    _subscriptions: Vec<Subscription>,
}

/// Re-publishes on every change of the store (`changed`).
pub(crate) fn watch(changed: crate::ede_docs::Changed, cx: &mut App) -> Option<Entity<Watch>> {
    let store = Store::try_global(cx).map(|store| (store.collections().clone(), store.state()))?;
    let (collections, sync_state) = store;
    Some(cx.new(move |cx: &mut Context<Watch>| {
        let on_change = move |_: &mut Watch, cx: &mut Context<Watch>| changed(cx);
        let mut subscriptions = collections.observe_all_with(cx, on_change.clone());
        subscriptions.push(cx.observe(&sync_state, move |this: &mut Watch, _, cx| on_change(this, cx)));
        Watch { _subscriptions: subscriptions }
    }))
}

pub(crate) fn open(key: &str, go: crate::ede_docs::Go, changed: crate::ede_docs::Changed, cx: &mut App) -> Option<Box<dyn crate::ede_docs::DocPage>> {
    let board_id = key.strip_prefix(PREFIX).filter(|id| !id.is_empty())?.to_string();
    let watch = watch(changed, cx);
    Some(Box::new(BoardPage { board_id, state: Rc::default(), go, _watch: watch }))
}

/// A page whose board or issue is not in the store once it synced: the
/// window says so instead of loading forever.
pub(crate) fn not_found(surface: &str, icon: &str, title: &str) -> Value {
    json!({
        "surfaceId": surface,
        "root": {"id": format!("{surface}-missing"), "component": "EmptyState", "props": {"icon": icon, "title": title}},
        "data": {},
    })
}

/// A status's glyph and colour as THE Status Select draws it.
pub(crate) fn status_glyph(status: &domain::statuses::ResolvedStatus) -> (String, String) {
    let props = domain::issue_property_select::status_select_props(&crate::property_select::status_rows(std::slice::from_ref(status)), None, false, None);
    let option = &props["options"][0];
    (option["icon"].as_str().unwrap_or_default().to_string(), option["iconColor"].as_str().unwrap_or_default().to_string())
}

/// A priority's glyph and colour as THE Priority Select draws it.
pub(crate) fn priority_glyph(priority: domain::IssuePriority) -> (String, String) {
    let props = domain::issue_property_select::priority_select_props(None, None);
    let wire = priority.as_wire().unwrap_or("none");
    props["options"].as_array().into_iter().flatten().find(|o| o["value"] == wire).map_or_else(Default::default, |o| (o["icon"].as_str().unwrap_or_default().to_string(), o["iconColor"].as_str().unwrap_or_default().to_string()))
}

/// A glyph as a Row's or Section's leading Icon.
pub(crate) fn glyph_node(id: &str, (name, color): (String, String)) -> Value {
    let mut props = json!({"name": name, "size": "sm"});
    if !color.is_empty() {
        props["color"] = json!(color);
    }
    json!({"id": id, "component": "Icon", "props": props})
}

/// A person's Avatar (their picture, else their initials).
pub(crate) fn avatar_node(id: &str, user: &domain::rows::User) -> Value {
    let mut props = json!({"name": crate::comments::author_label(Some(user)), "size": "sm", "seed": user.id});
    if let Some(image) = user.image.as_deref().filter(|image| !image.is_empty()) {
        props["src"] = json!(image);
    }
    json!({"id": id, "component": "Avatar", "props": props})
}

/// The row of one issue (`id` = its node id): the status glyph, the mono
/// identifier and the title, its labels and assignee at the end; a press
/// opens it.
pub(crate) fn issue_row(id: &str, issue: &domain::rows::Issue, labels: &[domain::rows::Label], depth: usize, cx: &App) -> Value {
    let status = crate::queries::resolve_issue_status(cx, issue);
    let mut trailing: Vec<Value> = labels
        .iter()
        .map(|label| {
            let mut props = json!({"label": label.name, "shape": "pill"});
            if let Some(color) = label.color.as_deref().filter(|c| !c.is_empty()) {
                props["dot"] = json!(color);
            }
            json!({"id": format!("{id}_label_{}", label.id), "component": "Chip", "props": props})
        })
        .collect();
    if let Some(user) = issue.assignee_id.as_deref().and_then(|uid| Store::try_global(cx).and_then(|store| store.collections().users.read(cx).get(uid).cloned())) {
        trailing.push(avatar_node(&format!("{id}_assignee"), &user));
    }
    let mut slots = json!({"leading": glyph_node(&format!("{id}_status"), status_glyph(&status))});
    if !trailing.is_empty() {
        slots["trailing"] = json!({"id": format!("{id}_end"), "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "align": "center"}, "children": trailing});
    }
    let mut props = json!({"title": issue.title, "identifier": issue.identifier, "pressable": true});
    if depth > 0 {
        props["depth"] = json!(depth);
    }
    json!({"id": id, "component": "Row", "props": props, "slots": slots, "on": {"press": {"event": {"name": "open", "context": {"identifier": issue.identifier}}}}})
}

impl BoardPage {
    fn document(&self, cx: &mut App) -> Value {
        let Some(store) = Store::try_global(cx) else { return Value::Null };
        let boards = store.collections().boards.read(cx);
        // A link names the board by its id or its slug.
        let found = boards.get(&self.board_id).cloned().or_else(|| boards.iter().find(|board| board.slug.as_deref().is_some_and(|slug| slug.eq_ignore_ascii_case(&self.board_id))).map(|board| board.clone()));
        let Some(board) = found else {
            // Still syncing = the Skeleton; synced = it is gone or not ours.
            return if boards.is_ready() { not_found("ede-board", "nav-boards", "Board not found") } else { Value::Null };
        };
        let board_id = board.id.clone();
        let me = crate::queries::active_account(cx).map(|account| account.user_id);
        let mine = me.as_deref().map(|me| crate::queries::my_issues(cx, &board_id, me));
        let mine_count: usize = mine.as_ref().map_or(0, |data| data.groups.iter().map(|g| g.issues.len()).sum());
        let state = self.state.borrow();
        let tab = state.tab.clone().filter(|tab| tab == MINE && mine.is_some()).unwrap_or_else(|| ALL.to_string());
        let data = match (tab.as_str(), mine) {
            (MINE, Some(mine)) => mine,
            _ => crate::queries::board_board(cx, &board_id),
        };
        let chips = &CHATS.copy.board_chips;
        let mut mine_tab = json!({"label": chips.mine, "value": MINE});
        if mine_count > 0 {
            mine_tab["count"] = json!(mine_count);
        }
        let tabs = json!({
            "id": "board_tabs",
            "component": "Tabs",
            "props": {"tabs": [{"label": chips.all, "value": ALL}, mine_tab], "value": tab, "variant": "pill"},
            "on": {"change": {"event": {"name": "tab"}}},
        });
        let sections: Vec<Value> = data
            .groups
            .iter()
            .map(|group| {
                let key = group.status.group_key.clone();
                let rows: Vec<Value> = group
                    .issues
                    .iter()
                    .zip(group.depths.iter().copied().chain(std::iter::repeat(0)))
                    .map(|(issue, depth)| {
                        let labels = data.labels_by_issue.get(&issue.id).map(|labels| labels.as_slice().to_vec()).unwrap_or_default();
                        issue_row(&format!("row_{}", issue.id), issue, &labels, depth, cx)
                    })
                    .collect();
                json!({
                    "id": format!("group_{key}"),
                    "component": "Section",
                    "props": {"title": group.status.name, "count": group.issues.len(), "collapsible": true, "open": !state.folded.contains(&key), "tree": group.depths.iter().any(|d| *d > 0)},
                    "slots": {"leading": glyph_node(&format!("group_{key}_glyph"), status_glyph(&group.status))},
                    "on": {"change": {"event": {"name": "fold", "context": {"status": key}}}},
                    "children": rows,
                })
            })
            .collect();
        let body = if sections.is_empty() && data.is_ready {
            vec![json!({"id": "board_empty", "component": "EmptyState", "props": {"icon": "nav-issues", "title": "No issues"}})]
        } else {
            sections
        };
        let root = json!({
            "id": "board_root",
            "component": "Stack",
            "props": {"direction": "vertical", "gap": "sm", "align": "stretch"},
            "children": [
                {"id": "board_head", "component": "Box", "style": {"padding": "$spacing.sm"}, "children": [tabs]},
                {"id": "board_groups", "component": "Stack", "props": {"direction": "vertical", "gap": "none", "align": "stretch"}, "children": body},
            ],
        });
        json!({"surfaceId": SURFACE_ID, "root": root, "data": {}, "title": board.name, "icon": board.icon, "teamId": board.team_id})
    }

    fn act(&self, name: &str, context: &Value, payload: &Option<Value>, cx: &mut App) -> Result<(), String> {
        match name {
            "tab" => {
                let value = crate::ede_composer::picked(payload, context).ok_or("no tab")?;
                self.state.borrow_mut().tab = Some(value);
                Ok(())
            }
            "fold" => {
                let key = context["status"].as_str().ok_or("no status")?.to_string();
                let mut state = self.state.borrow_mut();
                if !state.folded.remove(&key) {
                    state.folded.insert(key);
                }
                Ok(())
            }
            "open" => {
                let identifier = context["identifier"].as_str().filter(|id| !id.is_empty()).ok_or("no issue")?;
                (self.go)(format!("{}{identifier}", crate::ede_issue::PREFIX), cx);
                Ok(())
            }
            other => Err(format!("no board action {other}")),
        }
    }
}

impl crate::ede_docs::DocPage for BoardPage {
    fn doc(&self, cx: &mut App) -> Value {
        if crate::queries::active_account(cx).is_none() {
            return Value::Null;
        }
        self.document(cx)
    }

    fn event(&self, event: DocEvent, cx: &mut App) -> Result<(), String> {
        match event {
            DocEvent::Action { name, context, payload, .. } => {
self.act(&name, &context, &payload, cx)
            }
            // A Tabs' or Section's state reaches the holder as its action.
            DocEvent::Input { .. } => Ok(()),
        }
    }
}

/// #EDE-363: the page's document with no session (the goldens' demo pages).
pub(crate) fn demo_doc(board_id: &str, cx: &mut App) -> Value {
    let page = BoardPage { board_id: board_id.to_string(), state: Rc::default(), go: Rc::new(|_, _| {}), _watch: None };
    page.document(cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_named_board_is_a_page() {
        assert!(is_board_page("board:b1"));
        assert!(!is_board_page("board:"));
        assert!(!is_board_page("issue:EXP-1"));
    }

    #[test]
    fn a_glyph_carries_its_colour() {
        let node = glyph_node("g", ("progress-2-4".into(), "#f2c94c".into()));
        assert_eq!(node["props"]["color"], "#f2c94c");
        assert!(glyph_node("g", ("x".into(), String::new()))["props"].get("color").is_none());
        let (icon, _) = priority_glyph(domain::IssuePriority::Urgent);
        assert!(!icon.is_empty(), "urgent has THE Priority Select's glyph");
    }
}
