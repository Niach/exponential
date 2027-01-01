//! #EDE-362: THE Chats list (chats.json, the app's Chats page,
//! [`crate::chats_view`]) as eDE's shell draws it: the page `chats` of
//! [`crate::ede_docs`]. The app's page is a gpui view, so the holder builds
//! the same list from the catalogue over the same model
//! ([`crate::session_data::chats_model_all`], every member team): the
//! heading with Mark all read while a listed chat has an unread reply, the
//! Agents and Apps sections, then `chat_sections` under their headers with
//! the Archived entry leading Chats; the Archived page flat behind a back
//! row. A row's press asks the shell to `go` on: `chat:<root>` (the shell's
//! chat window), `assistant`, or `new:agent:<id>` (the New composer on an
//! agent nobody talked to yet).
//!
//! Events: `open {key}`, `archived`, `back`, `markAllRead`.

use std::{cell::RefCell, rc::Rc};

use api::bus::DocEvent;
use domain::chats::{chat_sections, AgentChatRow, AppChatRow, ChatListView, ChatRow, ChatSectionKey, CHATS};
use gpui::{App, AppContext as _, Context, Entity, Subscription};
use serde_json::{json, Value};
use sync::Store;

/// The page's key.
pub(crate) const PAGE: &str = "chats";

/// The document's surface id.
const SURFACE_ID: &str = "ede-chats";

/// What the page draws: the model's parts, as plain rows.
#[derive(Debug, Clone, Default)]
pub(crate) struct ChatsInput {
    pub ready: bool,
    pub view: ChatListView,
    pub agents: Vec<AgentChatRow>,
    pub apps: Vec<AppChatRow>,
    pub rows: Vec<ChatRow>,
    pub archived_rows: Vec<ChatRow>,
    pub archived: usize,
    /// Mark all read is busy.
    pub marking: bool,
}

/// The chats a Mark all read would mark (chats.json MARK ALL READ).
fn unread_ids(input: &ChatsInput) -> Vec<String> {
    if !input.ready || input.view != ChatListView::List {
        return Vec::new();
    }
    let listed: Vec<domain::chats::ChatMarkAllRow<'_>> = input
        .rows
        .iter()
        .map(|row| domain::chats::ChatMarkAllRow { session_id: Some(row.session_id.as_str()), unread_count: row.unread_count })
        .chain(input.agents.iter().map(|row| domain::chats::ChatMarkAllRow { session_id: row.session_id.as_deref(), unread_count: row.unread_count }))
        .chain(input.apps.iter().map(|row| domain::chats::ChatMarkAllRow { session_id: row.session_id.as_deref(), unread_count: row.unread_count }))
        .collect();
    domain::chats::chats_mark_all_read(&listed, input.view)
}

fn press(key: &str) -> Value {
    json!({"press": {"event": {"name": "open", "context": {"key": key}}}})
}

/// The unread count at a row's end, else its needs-you mark.
fn trailing(id: &str, unread: usize, needs_you: bool) -> Option<Value> {
    if unread > 0 {
        return Some(json!({"id": format!("{id}.unread"), "component": "CountBadge", "props": {"count": unread}}));
    }
    needs_you.then(|| json!({"id": format!("{id}.needs"), "component": "Icon", "props": {"name": "nav-needs-you", "size": "sm", "tone": "warning"}}))
}

fn row_node(id: String, title: &str, subtitle: &str, meta: &str, icon: &str, key: Option<String>, trailing: Option<Value>, dim: bool) -> Value {
    let mut node = json!({
        "id": id,
        "component": "Row",
        "props": {"title": title, "subtitle": subtitle, "meta": meta, "icon": icon, "pressable": key.is_some()},
    });
    if let Some(trailing) = trailing {
        node["slots"] = json!({"trailing": trailing});
    }
    if let Some(key) = key {
        node["on"] = press(&key);
    }
    if dim {
        node["style"] = json!({"opacity": CHATS.shell.dim_opacity});
    }
    node
}

/// One chat row: its lead glyph, title, preview, time.
fn chat_row(row: &ChatRow) -> Value {
    let id = format!("{}-{}", CHATS.test_ids.chat_row, row.session_id);
    let trailing = trailing(&id, row.unread_count, row.needs_you);
    row_node(id, &row.title, &row.preview.text, &row.time, &CHATS.shell.chat_lead, Some(format!("chat:{}", row.session_id)), trailing, row.dim)
}

/// An agent row: the Assistant's opens its conversation (the holder
/// resolves it), another's its conversation, else the New composer on it.
fn agent_row(row: &AgentChatRow) -> Value {
    let id = format!("{}-agent-{}", CHATS.test_ids.chat_row, row.agent_id);
    let key = match (&row.session_id, row.assistant) {
        (_, true) => crate::ede_chat::ASSISTANT_PAGE.to_string(),
        (Some(session), false) => format!("chat:{session}"),
        (None, false) => format!("new:agent:{}", row.agent_id),
    };
    let icon = if row.assistant { crate::ede_chat::ASSISTANT_ICON } else { "settings-agents" };
    let trailing = trailing(&id, row.unread_count, row.needs_you);
    row_node(id, &row.name, &row.preview.text, &row.time, icon, Some(key), trailing, false)
}

/// An app row: its session's chat (none yet: no press).
fn app_row(row: &AppChatRow) -> Value {
    let id = format!("{}-{}", CHATS.test_ids.app_row, row.app_id);
    let trailing = trailing(&id, row.unread_count, row.needs_you);
    row_node(id, &row.name, &row.preview.text, &row.time, row.icon.as_deref().unwrap_or("nav-apps"), row.session_id.as_ref().map(|s| format!("chat:{s}")), trailing, false)
}

fn section(id: &str, title: &str, rows: Vec<Value>) -> Value {
    json!({"id": id, "component": "Section", "props": {"title": title}, "children": rows})
}

fn empty(icon: &str, title: &str) -> Value {
    json!({"id": "chats_empty", "component": "EmptyState", "props": {"icon": icon, "title": title, "size": "page"}})
}

/// The page's tree now (the catalogue's parts).
pub(crate) fn tree(input: &ChatsInput) -> Value {
    let mut children: Vec<Value> = Vec::new();
    if input.view == ChatListView::Archived {
        children.push(json!({
            "id": "chats_back", "component": "Button",
            "props": {"label": CHATS.copy.title, "icon": "ui-back", "variant": "ghost", "size": "sm"},
            "style": {"alignSelf": "flex-start"},
            "on": {"press": {"event": {"name": "back"}}},
        }));
    } else {
        let mut head = vec![
            json!({"id": "chats_title", "component": "Heading", "props": {"text": CHATS.copy.title, "level": "h3"}}),
            json!({"id": "chats_head_fill", "component": "Box", "style": {"flexGrow": 1}}),
        ];
        if !unread_ids(input).is_empty() {
            head.push(json!({
                "id": "chats-mark-all-read", "component": "Button",
                "props": {"label": CHATS.copy.selection.mark_all_read, "icon": "notification-mark-read", "variant": "ghost", "size": "sm", "disabled": input.marking},
                "on": {"press": {"event": {"name": "markAllRead"}}},
            }));
        }
        children.push(json!({"id": "chats_head", "component": "Stack", "props": {"direction": "horizontal", "align": "center", "gap": "sm"}, "children": head}));
    }
    if !input.ready {
        // Skeletons, never "Loading…" (feedback-states.json).
        children.push(json!({"id": "chats_skeleton", "component": "Skeleton", "props": {"rows": 6, "rowHeight": 52}}));
    } else if input.view == ChatListView::Archived {
        if input.archived_rows.is_empty() {
            children.push(empty("ui-archive", &CHATS.copy.archived.empty));
        } else {
            children.push(section("chats_archived", &CHATS.copy.archived.title, input.archived_rows.iter().map(chat_row).collect()));
        }
    } else {
        if !input.agents.is_empty() {
            children.push(section("chats_agents", &CHATS.copy.sections.agents, input.agents.iter().map(agent_row).collect()));
        }
        if !input.apps.is_empty() {
            children.push(section("chats_apps", &CHATS.copy.sections.apps, input.apps.iter().map(app_row).collect()));
        }
        let sections = chat_sections(&input.rows);
        let mut bands = 0;
        for key in ChatSectionKey::ALL {
            let own: &[ChatRow] = sections.iter().find(|s| s.key == key).map_or(&[][..], |s| &s.rows[..]);
            let mut rows: Vec<Value> = Vec::new();
            if key == ChatSectionKey::Chats && input.archived > 0 {
                rows.push(json!({
                    "id": CHATS.test_ids.chat_archived, "component": "Row",
                    "props": {"title": CHATS.copy.archived.entry, "icon": "ui-archive", "meta": input.archived.to_string(), "chevron": "right", "pressable": true},
                    "on": {"press": {"event": {"name": "archived"}}},
                }));
            }
            rows.extend(own.iter().map(chat_row));
            if rows.is_empty() {
                continue;
            }
            bands += 1;
            children.push(section(&format!("chats_section_{key:?}"), key.title(), rows));
        }
        if bands == 0 && input.agents.is_empty() && input.apps.is_empty() {
            children.push(empty("nav-chats", crate::empty_state_copy::CHATS));
        }
    }
    json!({
        "id": "chats_page", "component": "Stack",
        "props": {"direction": "vertical", "gap": "md"},
        "style": {"padding": "$spacing.lg", "width": "100%"},
        "children": children,
    })
}

/// The page's own state.
#[derive(Default)]
struct State {
    view: ChatListView,
    marking: bool,
}

struct Watch {
    _subscriptions: Vec<Subscription>,
}

struct ChatsPage {
    state: Rc<RefCell<State>>,
    go: crate::ede_docs::Go,
    changed: crate::ede_docs::Changed,
    _watch: Option<Entity<Watch>>,
}

/// `ede_docs::open`'s arm for `chats`.
pub(crate) fn open(key: &str, go: crate::ede_docs::Go, changed: crate::ede_docs::Changed, cx: &mut App) -> Option<Box<dyn crate::ede_docs::DocPage>> {
    if key != PAGE {
        return None;
    }
    let store = Store::try_global(cx).map(|store| (store.collections().clone(), store.state()));
    let watch = store.map(|(collections, state)| {
        let changed = changed.clone();
        cx.new(move |cx: &mut Context<Watch>| {
            let on_change = move |_: &mut Watch, cx: &mut Context<Watch>| changed(cx);
            let mut subscriptions = collections.observe_all_with(cx, on_change.clone());
            subscriptions.push(cx.observe(&state, move |this: &mut Watch, _, cx| on_change(this, cx)));
            Watch { _subscriptions: subscriptions }
        })
    });
    Some(Box::new(ChatsPage { state: Rc::default(), go, changed, _watch: watch }))
}

impl ChatsPage {
    fn input(&self, cx: &mut App) -> ChatsInput {
        let ready = Store::try_global(cx).is_some_and(|store| store.collections().sessions.read(cx).is_ready());
        let model = crate::session_data::chats_model_all(cx);
        let state = self.state.borrow();
        ChatsInput {
            ready,
            view: state.view,
            agents: model.agent_rows.clone(),
            apps: model.app_rows.clone(),
            rows: model.list.rows.clone(),
            archived_rows: model.archived.rows.clone(),
            archived: model.list.archived,
            marking: state.marking,
        }
    }
}

impl crate::ede_docs::DocPage for ChatsPage {
    fn doc(&self, cx: &mut App) -> Value {
        if crate::queries::active_account(cx).is_none() {
            return Value::Null;
        }
        let input = self.input(cx);
        json!({"surfaceId": SURFACE_ID, "root": tree(&input), "data": {}})
    }

    fn event(&self, event: DocEvent, cx: &mut App) -> Result<(), String> {
        let DocEvent::Action { name, context, .. } = event else { return Ok(()) };
        match name.as_str() {
            "open" => {
                let key = context["key"].as_str().filter(|key| !key.is_empty()).ok_or("no chat")?;
                (self.go)(key.to_string(), cx);
            }
            "archived" | "back" => {
                self.state.borrow_mut().view = if name == "archived" { ChatListView::Archived } else { ChatListView::List };
                (self.changed)(cx);
            }
            "markAllRead" => {
                let ids = unread_ids(&self.input(cx));
                if ids.is_empty() || self.state.borrow().marking {
                    return Ok(());
                }
                self.state.borrow_mut().marking = true;
                (self.changed)(cx);
                let task = crate::chat_actions::mark_all_read(ids, cx);
                let (state, changed) = (self.state.clone(), self.changed.clone());
                cx.spawn(async move |cx| {
                    task.await;
                    cx.update(|cx| {
                        state.borrow_mut().marking = false;
                        changed(cx);
                    });
                })
                .detach();
            }
            other => return Err(format!("the Chats page has no `{other}`")),
        }
        Ok(())
    }
}

/// The demo's (the goldens') page: the Assistant and a team agent, a chat
/// that needs you, one that works, an unread one and two more, two archived.
#[cfg(test)]
pub(crate) fn demo_input() -> ChatsInput {
    use domain::chats::{ChatLead, ChatPreview, ChatPreviewKind};
    use domain::session_tree::ChatsListKey;
    let preview = |kind, text: &str| ChatPreview { kind, text: text.into() };
    let chat = |id: &str, title: &str, group, lead, kind, text: &str, time: &str, unread: usize, needs_you: bool, busy: bool| ChatRow {
        session_id: id.into(),
        team_id: "acme".into(),
        title: title.into(),
        device_id: Some("mint".into()),
        group,
        lead,
        preview: preview(kind, text),
        activity_at: String::new(),
        time: time.into(),
        unread_count: unread,
        needs_you,
        busy,
        word: None,
        waiting: None,
        wall: None,
        dim: false,
    };
    let agent = |id: &str, name: &str, assistant: bool, session: Option<&str>, text: &str, time: &str| AgentChatRow {
        agent_id: id.into(),
        session_id: session.map(String::from),
        name: name.into(),
        icon: "briefcase".into(),
        color: "#6366f1".into(),
        assistant,
        preview: preview(ChatPreviewKind::Agent, text),
        time: time.into(),
        activity_at: None,
        unread_count: 0,
        needs_you: false,
        busy: false,
    };
    ChatsInput {
        ready: true,
        view: ChatListView::List,
        agents: vec![
            agent("assistant", "Assistant", true, Some("a1"), "The nightly build is green again.", "09:12"),
            agent("crm", "CRM", false, None, "", ""),
        ],
        apps: Vec::new(),
        rows: vec![
            chat("s1", "EDE-232 start menu tree", ChatsListKey::NeedsYou, ChatLead::NeedsYou, ChatPreviewKind::Plan, "Plan: one tray for the inbox", "2m", 0, true, false),
            chat("s2", "Fix CI on #3590", ChatsListKey::Running, ChatLead::Working, ChatPreviewKind::Working, "Running cargo test -p uicore-model", "5m", 0, false, true),
            chat("s3", "Release notes", ChatsListKey::Recent, ChatLead::Open, ChatPreviewKind::Agent, "Drafted the notes for 0.2.61.", "1h", 2, false, false),
            chat("s4", "Sketch the idea board", ChatsListKey::Recent, ChatLead::Open, ChatPreviewKind::You, "You: keep it to one column", "Yesterday", 0, false, false),
            chat("s5", "Onboarding copy pass", ChatsListKey::Recent, ChatLead::Merged, ChatPreviewKind::Agent, "Merged #412.", "Mon", 0, false, false),
        ],
        archived_rows: Vec::new(),
        archived: 2,
        marking: false,
    }
}

/// The demo page's document (the goldens', `holder-docs.json`).
#[cfg(test)]
pub(crate) fn demo_doc() -> Value {
    json!({"surfaceId": SURFACE_ID, "root": tree(&demo_input()), "data": {}})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(node: &'a Value, id: &str) -> Option<&'a Value> {
        if node["id"] == id {
            return Some(node);
        }
        node["children"].as_array().into_iter().flatten().chain(node["slots"].as_object().into_iter().flat_map(|s| s.values())).find_map(|child| find(child, id))
    }

    #[test]
    fn the_list_is_the_apps_sections_and_rows() {
        let input = demo_input();
        let root = tree(&input);
        assert!(serde_json::from_value::<eui_core::NestedNode>(root.clone()).is_ok(), "a tree the view takes");
        assert_eq!(find(&root, "chats_agents").map(|s| s["children"].as_array().unwrap().len()), Some(2));
        let s1 = find(&root, &format!("{}-s1", CHATS.test_ids.chat_row)).expect("the chat row");
        assert_eq!(s1["on"]["press"]["event"]["context"]["key"], "chat:s1", "a row opens the shell's chat");
        assert_eq!(find(&root, &format!("{}-agent-assistant", CHATS.test_ids.chat_row)).unwrap()["on"]["press"]["event"]["context"]["key"], "assistant");
        assert_eq!(find(&root, &format!("{}-agent-crm", CHATS.test_ids.chat_row)).unwrap()["on"]["press"]["event"]["context"]["key"], "new:agent:crm", "no conversation yet: the composer on it");
        assert!(find(&root, &CHATS.test_ids.chat_archived).is_some(), "the Archived entry leads Chats");
        assert!(find(&root, "chats-mark-all-read").is_some(), "an unread chat offers Mark all read");
        let titles: Vec<&str> = root["children"].as_array().unwrap().iter().filter(|c| c["component"] == "Section").filter_map(|c| c["props"]["title"].as_str()).collect();
        assert_eq!(titles, [CHATS.copy.sections.agents.as_str(), ChatSectionKey::NeedsYou.title(), ChatSectionKey::Working.title(), ChatSectionKey::Unread.title(), ChatSectionKey::Chats.title()]);
    }

    #[test]
    fn the_archived_page_and_the_empty_states() {
        let mut input = ChatsInput { ready: true, view: ChatListView::Archived, ..ChatsInput::default() };
        assert!(find(&tree(&input), "chats_back").is_some());
        assert_eq!(find(&tree(&input), "chats_empty").unwrap()["props"]["title"], CHATS.copy.archived.empty);
        input.view = ChatListView::List;
        assert_eq!(find(&tree(&input), "chats_empty").unwrap()["props"]["title"], crate::empty_state_copy::CHATS);
        input.ready = false;
        assert!(find(&tree(&input), "chats_skeleton").is_some(), "skeletons while the sessions sync");
    }
}
