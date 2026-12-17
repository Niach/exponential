//! #EDE-258: the start menu's feeds. In eDE mode the holder publishes what
//! the shell's start menu navigates to the session bus's [`FeedBoard`]
//! ([`api::bus::Request::Feeds`]): one JSON object
//!
//! - `tree`: the IDE sidebar's roots in sidebar order (the Assistant, Home,
//!   Needs you, Chats, Drafts, then Devices, then each team), from the same
//!   input the sidebar draws (`shell_regions::sidebar_input` →
//!   `uicore_model::ide::ide_sidebar`, every team and folder open);
//! - `recents`: the newest root sessions of every team (the Chats model);
//! - `assistant`: the viewer's Assistant and the last messages of its chat;
//! - `account`: the signed-in account; `onLocal`: the store is a Local
//!   desktop's;
//! - #EDE-239 `sessions`: the sidebar's Active band for the taskbar's
//!   session area, each with its trace and waiting card
//!   ([`crate::ede_sessions`]; the traces read off the main thread, and
//!   read again every [`TRACE_REFRESH`] while a session works).
//!
//! Every key is an #EDE-237 window key (`ede_windows::window_key`'s
//! scheme), so a row's press is the bus's `page {key}`. Rebuilt ~100 ms
//! after any synced change, at most a tenth of the main thread under load
//! (#PERF-41, [`crate::duty_cycle`]); [`FeedBoard::set`] drops an equal
//! object.

use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
    time::Duration,
};

use api::bus::FeedBoard;
use gpui::{App, AppContext as _, Context, Entity, Global, Subscription};
use serde_json::{json, Value};
use sync::Store;
use uicore_model::ide::{IdeRow, IdeSidebar, IdeSidebarInput, IdeTone};

/// How long a change waits for the next before the feeds rebuild.
const DEBOUNCE: Duration = Duration::from_millis(100);

/// How often the feeds rebuild while a session of the area works (its
/// trace moves in the chat store, which no collection observes).
const TRACE_REFRESH: Duration = Duration::from_secs(3);

/// The most recent chats listed.
pub(crate) const RECENTS_MAX: usize = 10;

/// The Assistant's last messages listed.
pub(crate) const ASSISTANT_MESSAGES: usize = 4;

/// The feeds as the bus hands them out.
pub fn feed_board() -> Arc<FeedBoard> {
    static BOARD: OnceLock<Arc<FeedBoard>> = OnceLock::new();
    BOARD.get_or_init(Default::default).clone()
}

// ---- The pure mapping -----------------------------------------------------

/// What [`feed_tree`] maps besides the sidebar.
pub(crate) struct FeedTreeInput<'a> {
    pub(crate) sidebar: &'a IdeSidebar,
    /// The viewer's Assistant (its row's key).
    pub(crate) assistant_id: Option<&'a str>,
    /// Team id → its image URL.
    pub(crate) team_images: &'a HashMap<String, String>,
    /// Home's and Chats' items ([`recent_item`]s).
    pub(crate) recents: &'a [Value],
    /// Needs you's items.
    pub(crate) needs_you: &'a [Value],
}

/// A count label (`7`, `99+`) as a number; none = 0.
fn count_of(label: Option<&str>) -> usize {
    label.and_then(|label| label.trim_end_matches('+').parse().ok()).unwrap_or(0)
}

fn tone_of(tone: Option<IdeTone>, count: usize) -> Value {
    match tone {
        _ if count == 0 => Value::Null,
        Some(IdeTone::Attention) => json!("attention"),
        Some(IdeTone::Muted) => json!("muted"),
        None => Value::Null,
    }
}

/// A team row's kind as its concept icon (the sidebar paints its own glyph).
fn item_icon(kind: &str) -> &'static str {
    match kind {
        "board" => "nav-boards",
        "agent" => "settings-agents",
        "app" => "nav-apps",
        "session" => "action-chat",
        _ => "ui-folder",
    }
}

/// A team row's page key (`ede_windows::window_key`'s scheme).
fn item_key(kind: &str, id: &str) -> Option<String> {
    Some(match kind {
        "board" => format!("board:{id}"),
        "agent" => format!("agent:{id}"),
        "app" => format!("app:{id}"),
        "session" => format!("chat:{id}"),
        _ => return None,
    })
}

/// One item of a node (§2 Item).
#[allow(clippy::too_many_arguments)]
fn item(id: String, kind: &str, title: &str, subtitle: Option<&str>, icon: &str, depth: u8, count: usize, tone: Value, key: Option<String>) -> Value {
    json!({
        "id": id,
        "kind": kind,
        "title": title,
        "subtitle": subtitle,
        "icon": icon,
        "image": Value::Null,
        "depth": depth,
        "count": count,
        "tone": tone,
        "key": key,
    })
}

/// One root of the tree (§2 Node).
#[allow(clippy::too_many_arguments)]
fn node(id: &str, kind: &str, title: &str, icon: &str, image: Option<&str>, count: usize, tone: Value, key: Option<String>, items: Vec<Value>) -> Value {
    json!({
        "id": id,
        "kind": kind,
        "title": title,
        "icon": icon,
        "image": image,
        "count": count,
        "tone": tone,
        "key": key,
        "items": items,
    })
}

/// A team's rows under its team row: folders (`folder:<id>`, no key) and
/// items, one level up (the team row is the node).
fn team_items(rows: &[IdeRow]) -> Vec<Value> {
    rows.iter()
        .filter(|row| row.depth > 0)
        .map(|row| {
            let count = count_of(row.count.as_deref());
            let tone = tone_of(row.tone, count);
            let depth = row.depth - 1;
            match row.item.as_deref() {
                Some(kind) if row.kind == "item" => {
                    let key = item_key(kind, &row.id);
                    item(key.clone().unwrap_or_else(|| format!("{kind}:{}", row.id)), kind, &row.title, None, item_icon(kind), depth, count, tone, key)
                }
                _ => item(format!("folder:{}", row.id), "folder", &row.title, None, "ui-folder", depth, count, tone, None),
            }
        })
        .collect()
}

/// The tree (§2 `tree`): the sidebar's nav roots, Devices, then the teams.
pub(crate) fn feed_tree(input: &FeedTreeInput<'_>) -> Vec<Value> {
    let mut out = Vec::new();
    for row in &input.sidebar.nav {
        let count = count_of(row.count.as_deref());
        let tone = tone_of(row.tone, count);
        let (key, items) = match row.id.as_str() {
            "assistant" => match input.assistant_id {
                // #EDE-306: the holder resolves the member's Assistant itself.
                Some(_) => (Some(crate::session_bus::ASSISTANT_KEY.to_string()), Vec::new()),
                None => continue,
            },
            "home" => (Some("home".to_string()), input.recents.to_vec()),
            "needs-you" => (Some("needs-you".to_string()), input.needs_you.to_vec()),
            "chats" => (Some("chats".to_string()), input.recents.to_vec()),
            "drafts" => (Some("drafts".to_string()), Vec::new()),
            other => (Some(other.to_string()), Vec::new()),
        };
        out.push(node(&row.id, &row.id, &row.title, &row.icon, None, count, tone, key, items));
    }
    if let Some((head, devices)) = input.sidebar.devices.split_first() {
        let items = devices
            .iter()
            .map(|device| {
                let key = format!("device:{}", device.id);
                let tone = if device.muted { json!("muted") } else { Value::Null };
                item(key.clone(), "device", &device.title, None, &device.icon, 0, 0, tone, Some(key))
            })
            .collect();
        out.push(node("devices", "devices", &head.title, &head.icon, None, 0, Value::Null, None, items));
    }
    for team in &input.sidebar.teams {
        let Some(head) = team.rows.first() else { continue };
        let count = count_of(head.count.as_deref());
        let tone = tone_of(head.tone, count);
        let image = input.team_images.get(&team.id).map(String::as_str);
        out.push(node(&format!("team:{}", team.id), "team", &head.title, "ui-team", image, count, tone, None, team_items(&team.rows)));
    }
    out
}

/// One recent chat (§2 Item, kind `chat`).
pub(crate) fn recent_item(row: &domain::chats::ChatRow) -> Value {
    let count = if row.needs_you { row.unread_count.max(1) } else { row.unread_count };
    let tone = if row.needs_you { json!("attention") } else if count > 0 { json!("muted") } else { Value::Null };
    let key = format!("chat:{}", row.session_id);
    let subtitle = Some(row.preview.text.trim()).filter(|text| !text.is_empty());
    item(key.clone(), "chat", &row.title, subtitle, "action-chat", 0, count, tone, Some(key))
}

/// Needs you's items: the roots that need the viewer, once each, in the
/// rows' order (the chat's title, the ask under it).
pub(crate) fn needs_you_items(rows: &[domain::needs_you::NeedsYouRow]) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    rows.iter()
        .filter(|row| seen.insert(row.root_id.clone()))
        .map(|row| {
            let key = format!("chat:{}", row.root_id);
            let title = if row.chat.trim().is_empty() { row.title.as_str() } else { row.chat.as_str() };
            let subtitle = Some(row.title.as_str()).filter(|t| !t.trim().is_empty() && *t != title);
            item(key.clone(), "chat", title, subtitle, "action-chat", 0, 0, json!("attention"), Some(key))
        })
        .collect()
}

/// The Assistant's last [`ASSISTANT_MESSAGES`] messages of its chat
/// (oldest first): the person's (`out`) and the agent's (`in`) with a body;
/// system rows, cards without text and locked rows are left out.
pub(crate) fn assistant_messages(root_id: &str, rows: &[domain::rows::MessageRow]) -> Vec<Value> {
    let kept: Vec<Value> = rows
        .iter()
        .filter(|row| row.session_id == root_id)
        .filter_map(|row| {
            let side = match row.author_kind.as_deref() {
                Some("user") => "out",
                Some("agent") => "in",
                _ => return None,
            };
            let text = row.body.as_deref().map(str::trim).filter(|text| !text.is_empty())?;
            Some(json!({"id": row.id, "side": side, "text": text, "at": row.created_at}))
        })
        .collect();
    let skip = kept.len().saturating_sub(ASSISTANT_MESSAGES);
    kept.into_iter().skip(skip).collect()
}

/// §2's account: the name (else the email), a login (the email's local
/// part: nothing synced names one) and the email.
pub(crate) fn account_value(name: Option<&str>, email: &str) -> Value {
    let name = name.map(str::trim).filter(|name| !name.is_empty()).unwrap_or(email);
    let login = email.split('@').next().unwrap_or(email);
    json!({"name": name, "login": login, "email": email})
}

// ---- The holder's publisher -----------------------------------------------

struct Publisher {
    pending: bool,
    /// #PERF-41: the next rebuild waits until then ([`crate::duty_cycle`]):
    /// under load a rebuild costs 100-200 ms of the main thread, and a
    /// synced change every 100 ms rebuilt back to back.
    next_at: Option<std::time::Instant>,
    /// #EDE-239: a [`TRACE_REFRESH`] rebuild is on its way.
    ticking: bool,
    _subscriptions: Vec<Subscription>,
}

struct Feeds(#[allow(dead_code)] Entity<Publisher>);

impl Global for Feeds {}

/// eDE mode: publish the feeds now and after every synced change.
pub(crate) fn install(cx: &mut App) {
    if !crate::ede_component::is_component() || cx.has_global::<Feeds>() {
        return;
    }
    start(cx);
}

fn start(cx: &mut App) {
    let Some(store) = Store::try_global(cx) else { return };
    let collections = store.collections().clone();
    let state = store.state();
    let publisher = cx.new(|cx: &mut Context<Publisher>| {
        let mut subscriptions = collections.observe_all_with(cx, |this: &mut Publisher, cx| this.schedule(cx));
        subscriptions.push(cx.observe(&state, |this: &mut Publisher, _, cx| this.schedule(cx)));
        let mut this = Publisher { pending: false, next_at: None, ticking: false, _subscriptions: subscriptions };
        this.schedule(cx);
        this
    });
    cx.set_global(Feeds(publisher));
}

impl Publisher {
    fn schedule(&mut self, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        self.pending = true;
        let now = cx.background_executor().now();
        let wait = self.next_at.and_then(|at| at.checked_duration_since(now)).map_or(DEBOUNCE, |wait| wait.max(DEBOUNCE));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let Ok((mut feeds, reads)) = this.update(cx, |this, cx| {
                this.pending = false;
                let started = std::time::Instant::now();
                let gathered = gather(cx);
                this.next_at = crate::duty_cycle::next_run(started.elapsed(), cx.background_executor().now());
                gathered
            }) else {
                return;
            };
            // #EDE-239: the traces off the main thread, then the feeds.
            // #EDE-266: a run of this machine reads its own journal (live).
            let (store, data_dir) = cx.update(|cx| (crate::chat_store::store(cx), crate::coding_flow::coding_data_dir(cx)));
            if let (Some(store), false) = (store, reads.is_empty()) {
                let traces = cx.background_executor().spawn(async move { crate::ede_sessions::read_traces(&store, Some(data_dir.as_path()), &reads) }).await;
                crate::ede_sessions::with_traces(&mut feeds, &traces);
            }
            let working = feeds["sessions"].as_array().is_some_and(|sessions| sessions.iter().any(|s| s["state"] == "running"));
            feed_board().set(feeds);
            let tick = working && this.update(cx, |this, _| !std::mem::replace(&mut this.ticking, true)).unwrap_or(false);
            if tick {
                cx.background_executor().timer(TRACE_REFRESH).await;
                let _ = this.update(cx, |this, cx| {
                    this.ticking = false;
                    this.schedule(cx);
                });
            }
        })
        .detach();
    }
}

/// The feeds object (§2) from the store now, and the traces its sessions
/// still need (#EDE-239).
fn gather(cx: &mut App) -> (Value, Vec<crate::ede_sessions::TraceRead>) {
    let _span = tracing::trace_span!("ede.feeds").entered();
    let Some(store) = Store::try_global(cx) else { return (Value::Null, Vec::new()) };
    let collections = store.collections().clone();
    let signed_in = crate::queries::active_account(cx);
    let account = signed_in.as_ref().map(|account| account_value(account.name.as_deref(), &account.email)).unwrap_or(Value::Null);
    let on_local = crate::local_desktops::client(cx).is_some();
    if signed_in.is_none() {
        return (json!({"tree": [], "recents": [], "assistant": null, "account": account, "onLocal": on_local, "sessions": []}), Vec::new());
    }
    // The sidebar with every team, folder and Devices open.
    let sidebar_span = tracing::trace_span!("feeds.sidebar").entered();
    let mut input: IdeSidebarInput = crate::shell_regions::sidebar_input(cx);
    input.devices_open = true;
    input.closed.clear();
    input.editing_folder = None;
    for team in &mut input.teams {
        team.open = true;
    }
    let sidebar = uicore_model::ide::ide_sidebar(&input);
    drop(sidebar_span);
    let recents_span = tracing::trace_span!("feeds.recents").entered();
    let recents: Vec<Value> = crate::session_data::chats_model_all(cx).list.rows.iter().take(RECENTS_MAX).map(recent_item).collect();
    drop(recents_span);
    let needs_rows = tracing::trace_span!("feeds.needs_you").in_scope(|| crate::needs_you::rows_in_all_teams(cx));
    let needs_you = needs_you_items(&needs_rows);
    let (sessions, reads) = tracing::trace_span!("feeds.sessions").in_scope(|| crate::ede_sessions::gather(&input, &needs_rows, cx));
    let team_images: HashMap<String, String> = collections
        .teams
        .read(cx)
        .iter()
        .filter_map(|team| Some((team.id.clone(), team.icon_url.clone().filter(|url| !url.is_empty())?)))
        .collect();
    let assistant_row = input.assistant.clone();
    let tree = feed_tree(&FeedTreeInput { sidebar: &sidebar, assistant_id: assistant_row.as_ref().map(|a| a.id.as_str()), team_images: &team_images, recents: &recents, needs_you: &needs_you });
    // #EDE-306: a Local desktop's agent is not the member's Assistant: none
    // while on one (the shell keeps the login's), and the page key is the
    // holder's own resolver (`session_bus::ASSISTANT_KEY`).
    let _assistant_span = tracing::trace_span!("feeds.assistant").entered();
    let assistant = assistant_row.filter(|_| !on_local).map(|assistant| {
        let conversation = crate::session_data::my_conversation(&assistant.id, cx);
        let messages = conversation
            .as_ref()
            .map(|root| assistant_messages(&root.id, &crate::chat_window::chat_messages(&root.id, cx).rows))
            .unwrap_or_default();
        let busy = conversation.as_ref().is_some_and(|root| {
            crate::session_data::tree_of_root(&root.id, cx).iter().any(crate::session_data::session_is_working)
        });
        json!({"id": assistant.id, "name": assistant.name, "key": crate::session_bus::ASSISTANT_KEY, "messages": messages, "busy": busy})
    });
    (json!({"tree": tree, "recents": recents, "assistant": assistant, "account": account, "onLocal": on_local, "sessions": sessions}), reads)
}

/// The bus's `search {query}`: the synced issues of every member team
/// ranked by `domain::issue_search` in one pass, at most
/// [`uicore_model::START_MENU_ISSUE_LIMIT`], each a start menu issue's JSON
/// plus its page key. An empty query = none.
pub(crate) fn search(query: &str, cx: &App) -> Vec<Value> {
    let Some(store) = Store::try_global(cx) else { return Vec::new() };
    if query.trim().is_empty() {
        return Vec::new();
    }
    let collections = store.collections();
    let teams = collections.teams_sorted(cx);
    let boards = collections.boards.read(cx);
    // (issue, its team) across every team, with each team's statuses.
    let mut issues: Vec<(&domain::rows::Issue, &domain::rows::Team)> = Vec::new();
    let mut statuses: HashMap<String, Vec<domain::rows::IssueStatusRow>> = HashMap::new();
    for team in &teams {
        statuses.insert(team.id.clone(), crate::queries::team_statuses(cx, &team.id));
        issues.extend(collections.issue_refs_in_team(&team.id, cx).into_iter().map(|issue| (issue, team)));
    }
    let rows: Vec<domain::issue_search::SearchRow<'_>> = issues
        .iter()
        .map(|(issue, team)| {
            let status_name = issue
                .status_id
                .as_deref()
                .and_then(|id| statuses.get(&team.id)?.iter().find(|status| status.id == id))
                .map(|status| status.name.as_str());
            crate::picker::search_list::issue_search_row(issue, cx).with_status_name(status_name)
        })
        .collect();
    domain::issue_search::rank(&rows, query, uicore_model::START_MENU_ISSUE_LIMIT, &std::collections::HashSet::new())
        .into_iter()
        .take(uicore_model::START_MENU_ISSUE_LIMIT)
        .map(|ix| {
            let (issue, team) = issues[ix];
            let board = boards.get(&issue.board_id).map(|board| board.name.clone()).unwrap_or_default();
            json!({
                "id": issue.id,
                "identifier": issue.identifier,
                "title": issue.title,
                "status": issue.status.as_wire().unwrap_or("backlog"),
                "source": "team",
                "sourceId": team.id,
                "sourceName": team.name,
                "board": board,
                "key": format!("issue:{}", issue.id),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use uicore_model::ide::{IdeAssistantInput, IdeDeviceInput, IdeItemInput, IdeLayoutEntry, IdeTeamInput};

    fn sidebar() -> (IdeSidebarInput, IdeSidebar) {
        let input = IdeSidebarInput {
            assistant: Some(IdeAssistantInput { id: "as1".into(), name: "Assistant".into(), unread: 2, needs_you: false }),
            needs_you: 3,
            drafts: 0,
            devices: vec![
                IdeDeviceInput { id: "d1".into(), name: "mint".into(), icon: "device-desktop".into(), online: true, team_mark: None },
                IdeDeviceInput { id: "d2".into(), name: "box".into(), icon: "device-server".into(), online: false, team_mark: None },
            ],
            devices_open: true,
            teams: vec![IdeTeamInput {
                id: "t1".into(),
                name: "Exponential".into(),
                mark: "ide:team:t1".into(),
                open: true,
                owner: true,
                items: vec![
                    IdeItemInput { kind: "board".into(), id: "b1".into(), name: "Core".into(), icon: "ide:board:b1".into(), ..Default::default() },
                    IdeItemInput { kind: "agent".into(), id: "g1".into(), name: "Reviewer".into(), icon: "ide:agent:g1".into(), ..Default::default() },
                    IdeItemInput { kind: "session".into(), id: "s1".into(), name: "Fix it".into(), icon: "ide:run:s1".into(), ..Default::default() },
                ],
                layout: vec![
                    IdeLayoutEntry { id: "f1".into(), kind: "folder".into(), target_id: None, parent_id: None, name: Some("Work".into()), sort_order: 0.0 },
                    IdeLayoutEntry { id: "e1".into(), kind: "item".into(), target_id: Some("s1".into()), parent_id: Some("f1".into()), name: None, sort_order: 1.0 },
                ],
            }],
            ..Default::default()
        };
        let sidebar = uicore_model::ide::ide_sidebar(&input);
        (input, sidebar)
    }

    #[test]
    fn the_tree_is_the_sidebars_roots_in_order_with_page_keys() {
        let (_, sidebar) = sidebar();
        let images = HashMap::from([("t1".to_string(), "https://x/t1.png".to_string())]);
        let recents = vec![json!({"id": "chat:r1"})];
        let needs = vec![json!({"id": "chat:s1"})];
        let tree = feed_tree(&FeedTreeInput { sidebar: &sidebar, assistant_id: Some("as1"), team_images: &images, recents: &recents, needs_you: &needs });
        let ids: Vec<&str> = tree.iter().map(|n| n["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["assistant", "home", "needs-you", "chats", "devices", "team:t1"], "drafts only while it counts");
        assert_eq!(tree[0]["key"], "assistant", "the holder resolves the member's Assistant");
        assert_eq!(tree[0]["count"], 2);
        assert_eq!(tree[0]["tone"], "muted");
        assert_eq!(tree[0]["items"], json!([]));
        assert_eq!(tree[1]["key"], "home");
        assert_eq!(tree[1]["items"], json!(recents));
        assert_eq!(tree[2]["items"], json!(needs));
        assert_eq!(tree[2]["tone"], "attention");
        assert_eq!(tree[3]["items"], json!(recents));
        // Devices: no key, its rows keyed by device.
        assert_eq!(tree[4]["key"], Value::Null);
        assert_eq!(tree[4]["items"][0]["key"], "device:d1");
        assert_eq!(tree[4]["items"][0]["icon"], "device-desktop");
        assert_eq!(tree[4]["items"][1]["tone"], "muted", "offline");
        // A team: no key, its image, folders open, depth one up.
        let team = &tree[5];
        assert_eq!((team["kind"].as_str(), team["icon"].as_str(), team["image"].as_str()), (Some("team"), Some("ui-team"), Some("https://x/t1.png")));
        assert_eq!(team["key"], Value::Null);
        let rows: Vec<(String, String, u64, Value)> = team["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| (i["id"].as_str().unwrap().to_string(), i["kind"].as_str().unwrap().to_string(), i["depth"].as_u64().unwrap(), i["key"].clone()))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("folder:f1".to_string(), "folder".to_string(), 0, Value::Null),
                ("chat:s1".into(), "session".into(), 1, json!("chat:s1")),
                ("board:b1".into(), "board".into(), 0, json!("board:b1")),
                ("agent:g1".into(), "agent".into(), 0, json!("agent:g1")),
            ]
        );
        let session = &team["items"][1];
        // #EXP-2666: the Teams tree never badges.
        assert_eq!((session["count"].as_u64(), session["tone"].clone(), session["icon"].as_str()), (Some(0), Value::Null, Some("action-chat")));
        let board = &team["items"][2];
        assert_eq!((board["count"].as_u64(), board["tone"].clone(), board["icon"].as_str()), (Some(0), Value::Null, Some("nav-boards")));
        // Every key reopens a page.
        for node in &tree {
            for key in std::iter::once(&node["key"]).chain(node["items"].as_array().unwrap().iter().map(|i| &i["key"])).filter_map(Value::as_str) {
                // #EDE-306: `assistant` is the bus's own resolver (session_bus).
                assert!(key == crate::session_bus::ASSISTANT_KEY || crate::ede_windows::screen_of_key(key).is_some(), "{key}");
            }
        }
    }

    #[test]
    fn no_assistant_no_assistant_root() {
        let (mut input, _) = sidebar();
        input.assistant = None;
        input.drafts = 2;
        let sidebar = uicore_model::ide::ide_sidebar(&input);
        let tree = feed_tree(&FeedTreeInput { sidebar: &sidebar, assistant_id: None, team_images: &HashMap::new(), recents: &[], needs_you: &[] });
        let ids: Vec<&str> = tree.iter().map(|n| n["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["home", "needs-you", "chats", "drafts", "devices", "team:t1"]);
        assert_eq!(tree[3]["count"], 2);
        assert_eq!(tree[3]["items"], json!([]));
        assert_eq!(tree[5]["image"], Value::Null);
    }

    #[test]
    fn counts_read_their_labels() {
        assert_eq!(count_of(None), 0);
        assert_eq!(count_of(Some("7")), 7);
        assert_eq!(count_of(Some("99+")), 99);
    }

    fn message(id: &str, session: &str, author: &str, body: &str) -> domain::rows::MessageRow {
        domain::rows::MessageRow {
            id: id.into(),
            session_id: session.into(),
            author_kind: Some(author.into()),
            body: Some(body.into()),
            created_at: Some(format!("2026-11-27T10:00:0{id}Z")),
            ..Default::default()
        }
    }

    #[test]
    fn the_assistants_last_four_messages_oldest_first() {
        let rows = vec![
            message("1", "r", "user", "one"),
            message("2", "r", "agent", "two"),
            message("3", "r", "system", "joined"),
            message("4", "r", "agent", "  "),
            message("5", "child", "agent", "elsewhere"),
            message("6", "r", "user", "three"),
            message("7", "r", "agent", "four"),
            message("8", "r", "user", "five"),
        ];
        let out = assistant_messages("r", &rows);
        let texts: Vec<(&str, &str)> = out.iter().map(|m| (m["side"].as_str().unwrap(), m["text"].as_str().unwrap())).collect();
        assert_eq!(texts, [("in", "two"), ("out", "three"), ("in", "four"), ("out", "five")]);
        assert_eq!(out[0]["id"], "2");
        assert_eq!(out[0]["at"], "2026-11-27T10:00:02Z");
    }

    #[test]
    fn the_account_names_itself() {
        assert_eq!(account_value(Some("Danny"), "danny@x.at"), json!({"name": "Danny", "login": "danny", "email": "danny@x.at"}));
        assert_eq!(account_value(Some(" "), "a@b"), json!({"name": "a@b", "login": "a", "email": "a@b"}));
    }

    /// #PERF-41: ede.feeds' derive ([`gather`]) on the lag bench's account
    /// (~820 roots, ~4,100 sessions), idle and under load. DESKTOP-53 hung
    /// 2.7 s in it (`sidebar_agents_in_team`, a futex) while enet catch-up
    /// passes churned the allocator. `EXP_LAG_STRESS` = busy threads (as
    /// the lag bench), `EXP_FEEDS_CHURN` = threads that allocate and free
    /// like a catch-up pass (small rows and 90-360 KB buffers), with the
    /// app's 4-arena cap. Prints p50/p95/max per derive and where it went.
    ///
    /// ```sh
    /// EXP_LAG_STRESS=all EXP_FEEDS_CHURN=8 cargo test -p ui --release --lib feeds_bench -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "a release bench: run with --ignored --nocapture"]
    fn feeds_bench() {
        use std::time::Instant;
        // The app's allocator (`app::allocator::tune`): before any thread.
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        unsafe {
            libc::mallopt(libc::M_ARENA_MAX, 4);
            libc::mallopt(libc::M_MMAP_THRESHOLD, 256 * 1024);
            libc::mallopt(libc::M_TRIM_THRESHOLD, 1024 * 1024);
        }
        let (spans, _guard) = crate::span_clock::SpanClock::install();
        let (mut cx, _window, _dir) = crate::lag_bench::open_shell(crate::lag_bench::seed_shapes_of(crate::lag_bench::ROOTS, crate::lag_bench::RUNS));
        println!("[feeds] stress: {} busy threads", crate::lag_bench::stress());
        let churn: usize = std::env::var("EXP_FEEDS_CHURN").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
        for seed in 0..churn {
            std::thread::spawn(move || {
                // At nice 10, as the sync and engine threads run
                // (`thread_priority::background`).
                #[cfg(target_os = "linux")]
                unsafe {
                    libc::setpriority(libc::PRIO_PROCESS, libc::syscall(libc::SYS_gettid) as libc::id_t, 10);
                }
                let mut ring: std::collections::VecDeque<Vec<u8>> = std::collections::VecDeque::new();
                let mut x = 0x9e3779b97f4a7c15u64.wrapping_mul(seed as u64 + 1);
                loop {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    let size = if x % 64 == 0 { 90_000 + (x as usize >> 8) % 270_000 } else { 16 + (x as usize >> 8) % 512 };
                    ring.push_back(std::hint::black_box(vec![x as u8; size]));
                    if ring.len() > 4096 {
                        ring.pop_front();
                    }
                }
            });
        }
        println!("[feeds] churn: {churn} allocating threads");
        let signed_in = cx.update(|cx| crate::queries::active_account(cx).is_some());
        assert!(signed_in, "the bench's account is signed in");
        spans.reset();
        let mut feeds = Vec::new();
        let mut agents = Vec::new();
        let mut size = 0;
        for _ in 0..40 {
            let started = Instant::now();
            let (value, _) = cx.update(|cx| gather(cx));
            feeds.push(started.elapsed().as_secs_f64() * 1e3);
            size = value.to_string().len();
            let started = Instant::now();
            cx.update(|cx| {
                for t in 0..4 {
                    std::hint::black_box(crate::session_data::sidebar_agents_in_team(&format!("t{t}"), cx));
                }
            });
            agents.push(started.elapsed().as_secs_f64() * 1e3);
        }
        println!("[feeds] feeds JSON: {size} bytes");
        println!("[feeds] gather: {}", crate::lag_bench::stats(&feeds));
        crate::lag_bench::summary("ede.feeds gather", &feeds);
        println!("[feeds] sidebar_agents_in_team ×4 teams: {}", crate::lag_bench::stats(&agents));
        crate::lag_bench::summary("sidebar_agents_in_team x4", &agents);
        println!("[feeds] self time: {}", spans.top(20));
        // The allocator alone: 2,000 rounds of 64 small allocations on this
        // thread (what a derive does between its reads), the slowest rounds.
        let mut rounds = Vec::new();
        for _ in 0..2_000 {
            let started = Instant::now();
            let held: Vec<Vec<u8>> = (0..64).map(|n| std::hint::black_box(vec![n as u8; 24 + n * 8])).collect();
            drop(std::hint::black_box(held));
            rounds.push(started.elapsed().as_secs_f64() * 1e3);
        }
        println!("[feeds] 64 small allocations: {}", crate::lag_bench::stats(&rounds));
        crate::lag_bench::summary("64 allocations", &rounds);

        // #PERF-41: a sync storm (a session row written every 25 ms for 10 s
        // of the clock, what catch-up passes and CI deliver) with the
        // publisher running: its rebuilds and their main-thread time,
        // without the duty cycle (before) and with it.
        cx.update(|cx| start(cx));
        for cycle in [false, true] {
            crate::duty_cycle::enable_for_test(cycle);
            cx.advance_clock(std::time::Duration::from_secs(2));
            crate::lag_bench::drain(&mut cx);
            spans.reset();
            let started = Instant::now();
            for step in 0..400 {
                cx.update(|cx| {
                    let sessions = sync::Store::global(cx).collections().sessions.clone();
                    crate::lag_bench::seed_rows(
                        &sessions,
                        vec![json!({
                            "id": "s0-1", "team_id": "t0", "root_id": "s0-1", "user_id": "u1", "status": "idle", "busy": false, "shared": true, "cli": "claude",
                            "created_at": crate::lag_bench::at(1), "updated_at": crate::lag_bench::at(1_000 + step), "title": format!("Storm {step}"),
                        })],
                        cx,
                    );
                });
                cx.advance_clock(std::time::Duration::from_millis(25));
                crate::lag_bench::drain(&mut cx);
            }
            let wall = started.elapsed().as_secs_f64() * 1e3;
            let busy = spans.inclusive_ms("ede.feeds");
            println!("[feeds] storm duty_cycle={cycle}: {} rebuilds in 10 s of clock, {busy:.0} ms in ede.feeds of {wall:.0} ms wall ({:.0} %)", spans.entries("ede.feeds"), 100. * busy / wall);
            println!("[lag-summary] storm rebuild ms duty_cycle={cycle}\t{busy:.0}\t{}\t{wall:.0}\t0", spans.entries("ede.feeds"));
        }
    }
}
