//! #EDE-360: the Assistant's chat is the shell's own window. The shell
//! draws `chat.express` (the shared chat document, `uicore_model::chat`) as
//! ONE window (#EDE-239's singleton, like System Settings) over the
//! holder's data: the holder (`exponential-app`, the one store) resolves the
//! page the window shows, `assistant` (the member's Assistant conversation)
//! or `chat:<root>` (any root's transcript: the same document), into the
//! chat model's input (`ui::ede_chat`), long-polled on the session bus; the
//! presses go back on it (send, stop, answer, earlier, new, card).
//!
//! The draft never leaves the shell and never re-renders anything: the
//! document owns `/chat/draft`, the composer reports it (`ede_chat draft`),
//! and the shell only keeps it per page (#EDE-302), so a keystroke costs the
//! composer alone (#EDE-354). A send shows at once as the person's own
//! bubble marked `sending` (message-delivery.json) until the synced row
//! with its text lands.

use std::collections::HashMap;

use serde_json::{json, Value};
use uicore_model::chat::{ChatGroup, ChatInput, ChatRowInput};

/// The document (`apps/ede/ui/chat.express`).
pub const DOCUMENT: &str = "chat";

/// The window's app id (#EDE-363: every shell-drawn Exponential window's,
/// one taskbar button; the window is found by its title).
pub const APP_ID: &str = crate::pages::APP_ID;

/// The member's Assistant conversation (the holder resolves it).
pub const ASSISTANT_PAGE: &str = "assistant";

/// The page of a root's transcript.
pub fn chat_page(root: &str) -> String {
    format!("chat:{root}")
}

/// A sent line not synced back yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub page: String,
    pub text: String,
    /// Epoch ms of the send.
    pub at: i64,
}

/// How long an unanswered send keeps its `sending` bubble.
const PENDING_FOR_MS: i64 = 60_000;

/// The window's chat.
#[derive(Debug, Clone)]
pub struct Chat {
    /// The page shown.
    pub page: String,
    /// The holder's last data for `page` (`{page, input, more, glyphs,
    /// assistant}`; `null` while none arrived).
    pub data: Value,
    /// The composer's draft per page (#EDE-302).
    pub drafts: HashMap<String, String>,
    pub pending: Vec<Pending>,
    /// An `earlier` was asked for the page's current window.
    pub earlier_asked: bool,
}

impl Default for Chat {
    fn default() -> Self {
        Chat { page: ASSISTANT_PAGE.into(), data: Value::Null, drafts: HashMap::new(), pending: Vec::new(), earlier_asked: false }
    }
}

impl Chat {
    /// Shows `page`; true = it moved (its data is fetched anew).
    pub fn show(&mut self, page: &str) -> bool {
        if self.page == page {
            return false;
        }
        self.page = page.to_string();
        self.data = Value::Null;
        self.earlier_asked = false;
        true
    }

    /// The holder's data; true = it is the page's and it changed.
    pub fn accept(&mut self, data: Value) -> bool {
        if data["page"].as_str() != Some(self.page.as_str()) || data == self.data {
            return false;
        }
        if data["input"]["rows"].as_array().map(Vec::len) != self.data["input"]["rows"].as_array().map(Vec::len) {
            self.earlier_asked = false;
        }
        self.data = data;
        let synced = own_bodies(&self.data["input"]);
        let page = self.page.clone();
        self.pending.retain(|p| p.page != page || !synced.iter().any(|body| body.trim() == p.text.trim()));
        true
    }

    /// The draft of the page shown.
    pub fn draft(&self) -> String {
        self.drafts.get(&self.page).cloned().unwrap_or_default()
    }

    /// A send from the composer: its bubble shows at once, the draft goes.
    pub fn sent(&mut self, text: &str, now_ms: i64) {
        self.pending.push(Pending { page: self.page.clone(), text: text.trim().to_string(), at: now_ms });
        self.drafts.remove(&self.page);
    }

    /// The root the page shows (`None` = the Assistant's home).
    pub fn root(&self) -> Option<&str> {
        self.data["input"]["sessionId"].as_str()
    }

    /// The chat model's input now: the holder's, then the sends in flight.
    pub fn input(&self, now_ms: i64) -> ChatInput {
        let mut input: ChatInput = serde_json::from_value(self.data["input"].clone()).unwrap_or_default();
        input.draft = self.draft();
        // eDE's composer sends; THE `/` and "+" menus come with #EDE-355's composer.
        input.slash_commands = false;
        input.plus = Vec::new();
        let layout = domain::transcript_grouping::layout();
        let last_out = input.rows.iter().rev().find_map(|row| match row {
            ChatRowInput::Message { author, .. } => Some(author == "user"),
            _ => None,
        });
        let mut lead = last_out != Some(true);
        for (n, pending) in self.pending.iter().filter(|p| p.page == self.page && now_ms - p.at < PENDING_FOR_MS).enumerate() {
            let gap = if input.rows.is_empty() && n == 0 { 0.0 } else if lead { layout.gap_between } else { layout.gap_in_group };
            input.rows.push(ChatRowInput::Message {
                id: format!("pending:{}", pending.at),
                author: "user".into(),
                body: pending.text.clone(),
                name: None,
                time: String::new(),
                queued: false,
                group: Some(ChatGroup { side: Some("out".into()), avatar: None, indent: false, link: None, gap: gap as u32, tail: lead }),
                status: Some("sending".into()),
                highlight: None,
            });
            lead = false;
        }
        // The paging row: painting it pulls the older messages in.
        if self.more() && input.session_id.is_some() {
            input.rows.insert(0, ChatRowInput::Host { id: "page".into() });
        }
        // A send before the conversation exists: the conversation face at once.
        if input.session_id.is_none() && !input.rows.is_empty() {
            input.session_id = Some(String::new());
            if input.title.is_empty() {
                if let Some(agent) = input.agents.first() {
                    input.title = agent.name.clone();
                    input.icon = agent.icon.clone();
                }
            }
        }
        input
    }

    /// `/chatting`: the document's model, plus what eDE's chat has no part
    /// for yet (no CLI setup: the Assistant runs on the member's devices;
    /// find in chat closed).
    pub fn chatting(&self, now_ms: i64) -> Value {
        let view = uicore_model::chat::chat_view(&self.input(now_ms));
        let mut value = serde_json::to_value(&view).unwrap_or_default();
        // The work between the messages: the holder's surfaces in the host rows' Embeds.
        if let Some(hosts) = self.data["hosts"].as_object().filter(|hosts| !hosts.is_empty()) {
            for row in value["rows"].as_array_mut().into_iter().flatten() {
                if let Some(surface) = row["id"].as_str().and_then(|id| hosts.get(id)).filter(|_| row["kind"] == "host") {
                    row["surface"] = surface.clone();
                }
            }
        }
        value["noCli"] = json!(false);
        value["setup"] = json!({"state": "idle", "message": "", "url": ""});
        value["find"] = json!({"open": false, "counter": "", "status": ""});
        value
    }

    /// Older messages exist (the transcript's top pulls them in).
    pub fn more(&self) -> bool {
        self.data["more"].as_bool() == Some(true)
    }

    /// The team agents' glyphs the rows name (`ide:agent:<id>` → icon, colour).
    pub fn glyph(&self, name: &str) -> Option<(String, u32)> {
        let glyph = self.data["glyphs"].get(name)?;
        let icon = glyph["icon"].as_str()?.to_string();
        let color = glyph["color"].as_str().and_then(|c| c.strip_prefix('#')).and_then(|c| u32::from_str_radix(c, 16).ok()).unwrap_or(0x737373);
        Some((icon, color))
    }
}

/// The bodies of the person's own messages in a chat model input.
fn own_bodies(input: &Value) -> Vec<&str> {
    input["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["type"] == "message" && row["author"] == "user")
        .filter_map(|row| row["body"].as_str())
        .collect()
}

/// One press of the document (`ede_chat {action, …}`).
#[derive(Debug, Clone, PartialEq)]
pub enum Press {
    Send { text: String },
    Draft { text: String },
    Stop,
    New,
    /// A card's or a relay's session.
    Open { session_id: String },
    /// A question's option.
    Answer { message_id: String, answer: String },
    /// The home's agent row (the Assistant is the only one listed).
    Pick,
}

/// `ede_chat`'s args as a press; `None` = not one this window serves (the
/// `/` menu, attachments, find: #EDE-355's composer brings those).
pub fn press(args: &Value) -> Option<Press> {
    let text = || args["text"].as_str().unwrap_or("").to_string();
    Some(match args["action"].as_str()? {
        "send" => Press::Send { text: text() },
        "draft" => Press::Draft { text: text() },
        "stop" => Press::Stop,
        "new" => Press::New,
        "open" => Press::Open { session_id: args["sessionId"].as_str().filter(|id| !id.is_empty())?.to_string() },
        "answer" => Press::Answer { message_id: args["messageId"].as_str()?.to_string(), answer: args["answer"].as_str()?.to_string() },
        "pick" => Press::Pick,
        _ => return None,
    })
}

// ---- The holder's end (#EDE-359's `doc` / `doc-event` on the session bus) ----

const RETRY: std::time::Duration = std::time::Duration::from_secs(2);
const RETRY_UNSUPPORTED: std::time::Duration = std::time::Duration::from_secs(60);

fn bus_path() -> std::path::PathBuf {
    api::bus::socket_path(&api::default_data_dir())
}

/// The page's data out of a `doc` reply (`{root: null, data}`), marked with
/// the page it is for.
fn page_data(key: &str, doc: &Value) -> Option<Value> {
    let mut data = doc.get("data").filter(|data| data.is_object())?.clone();
    data["page"] = json!(key);
    Some(data)
}

/// Follows the holder's page on a thread of its own while the window is
/// open: `watch` names the page (`None` = the window closed: stop); every
/// change is sent on `tx`.
pub fn follow(watch: std::sync::mpsc::Receiver<Option<String>>, tx: std::sync::mpsc::Sender<Value>) {
    let spawned = std::thread::Builder::new().name("ede-shell-assistant-chat".into()).spawn(move || {
        let path = bus_path();
        let mut page: Option<String> = None;
        let mut after: Option<u64> = None;
        loop {
            let next = if page.is_none() {
                match watch.recv() {
                    Ok(next) => Some(next),
                    Err(_) => return,
                }
            } else {
                watch.try_iter().last()
            };
            if let Some(next) = next {
                if next != page {
                    page = next;
                    after = None;
                }
            }
            let Some(key) = page.clone() else { continue };
            let pause = match api::bus::Client::connect(&path, api::bus::DOC_TIMEOUT).and_then(|mut client| client.doc(&key, after)) {
                Ok(Some((generation, doc))) => {
                    let fresh = after != Some(generation);
                    after = Some(generation);
                    match page_data(&key, &doc) {
                        Some(data) if fresh => {
                            if tx.send(data).is_err() {
                                return;
                            }
                            None
                        }
                        Some(_) => None,
                        // Signed out, or the holder has no such page yet.
                        None => Some(RETRY),
                    }
                }
                Ok(None) => Some(RETRY_UNSUPPORTED),
                Err(_) => Some(RETRY),
            };
            if let Some(pause) = pause {
                std::thread::sleep(pause);
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("assistant chat: {e}");
    }
}

/// The page's data now, once (a page just shown: the long poll may still
/// wait on the one before).
pub fn fetch(key: String, tx: std::sync::mpsc::Sender<Value>) {
    std::thread::spawn(move || {
        if let Ok(Some((_, doc))) = api::bus::Client::connect(&bus_path(), api::bus::DOC_TIMEOUT).and_then(|mut client| client.doc(&key, None)) {
            if let Some(data) = page_data(&key, &doc) {
                let _ = tx.send(data);
            }
        }
    });
}

/// One press to the page's holder (`send`, `stop`, `answer`, `earlier`,
/// `new`, `card`), off the main loop.
pub fn act(key: &str, name: &str, context: Value) {
    let (key, name) = (key.to_string(), name.to_string());
    std::thread::spawn(move || {
        let event = api::bus::DocEvent::Action { name: name.clone(), event: "press".into(), component_id: String::new(), context, payload: None };
        match api::bus::doc_event(&bus_path(), &key, event) {
            Ok(Ok(())) => {}
            Ok(Err(reason)) => tracing::warn!(%key, %name, %reason, "assistant chat: refused"),
            Err(e) => tracing::warn!(%key, %name, "assistant chat: {e}"),
        }
    });
}

/// The goldens' chat (`EDE_SHELL_DEMO`): the Assistant's conversation of
/// the start menu's demo, grouped like the holder groups it.
pub fn demo() -> Value {
    let message = |id: &str, author: &str, body: &str, time: &str| json!({"type": "message", "id": id, "author": author, "body": body, "name": null, "time": time, "queued": false});
    let mut rows: Vec<ChatRowInput> = vec![
        serde_json::from_value(message("m1", "user", "Anything blocked on the Desktop board?", "11:48")).expect("a row"),
        serde_json::from_value(message("m2", "agent", "One thing: **#3590** fails its gate on a stale migration test. I started **Fix CI on #3590** on the homelab.", "11:49")).expect("a row"),
        serde_json::from_value(json!({"type": "card", "id": "c1", "icon": "session-tree", "title": "Fix CI on #3590", "text": "Working", "target": "s2", "surface": null})).expect("a row"),
        serde_json::from_value(message("m3", "user", "Thanks. Ping me when it's green.", "11:50")).expect("a row"),
        ChatRowInput::Host { id: "work:t1".into() },
        ChatRowInput::Host { id: "work:w1".into() },
        serde_json::from_value(json!({"type": "question", "id": "q1", "question": "Merge #3590 once the gate is green?", "options": [{"label": "Yes", "description": null}, {"label": "No", "description": null}], "custom": false, "multi": false, "waiting": true, "answer": null, "surface": null})).expect("a row"),
    ];
    demo_group(&mut rows);
    let input = ChatInput {
        session_id: Some("r0".into()),
        title: "Assistant".into(),
        icon: "brand-exponential".into(),
        bubbles: true,
        agents: vec![uicore_model::chat::ChatAgentInput { id: "a0".into(), name: "Assistant".into(), icon: "brand-exponential".into() }],
        agent_id: Some("a0".into()),
        rows,
        ..Default::default()
    };
    json!({"page": ASSISTANT_PAGE, "input": input, "more": false, "glyphs": {}, "assistant": "a0", "hosts": demo_work()})
}

/// The demo's work, as the holder's `ede_chat_work` draws it: a run of
/// calls under its group caption, a workflow's Work card.
fn demo_work() -> Value {
    let layout = domain::transcript_grouping::layout();
    let indent = (layout.avatar + layout.avatar_gap).round();
    let surface = |root: Value| json!({"version": "1.0", "root": {"id": "indent", "component": "Box", "style": {"paddingLeft": indent, "paddingTop": 8, "paddingBottom": 4, "width": "100%", "display": "flex", "flexDirection": "column", "alignItems": "stretch"}, "children": [root]}, "data": {}});
    let line = |id: &str, title: &str, icon: &str| json!({"id": id, "component": "TraceItem", "props": {"title": title, "icon": icon, "status": "done", "size": "sm"}});
    let lane = |id: &str, title: &str, description: &str, status: &str| json!({"id": id, "component": "TraceItem", "props": {"title": title, "icon": "trace-subagent", "description": description, "status": status, "size": "sm"}});
    let segment = |id: &str, fill: &str, color: &str| json!({"id": id, "component": "Box", "style": {"flexGrow": 1, "flexBasis": 0, "height": 3, "borderRadius": 2, "backgroundColor": "$color.muted", "overflow": "hidden"}, "children": [{"id": format!("{id}_fill"), "component": "Box", "style": {"width": fill, "height": 3, "backgroundColor": color}}]});
    json!({
        "work:t1": surface(json!({"id": "root", "component": "Trace", "props": {"size": "sm"}, "children": [
            {"id": "group", "component": "TraceItem", "props": {"title": "Ran 1 command · searched 1 time", "icon": "trace-tool", "status": "done", "size": "sm", "collapsible": true, "open": true}, "children": [
                line("line_0", "Searched the gate's runs", "trace-search"),
                line("line_1", "Ran bun test migrations", "trace-terminal"),
            ]},
        ]})),
        "work:w1": surface(json!({"id": "root", "component": "Card", "props": {"padded": true, "style": {"width": "100%"}}, "style": {"width": "100%"}, "children": [
            {"id": "head", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": 8, "height": 32}, "children": [
                {"id": "head_icon", "component": "Icon", "props": {"name": "session-tree", "size": "sm"}},
                {"id": "head_name", "component": "Text", "props": {"text": "Watch #3590", "variant": "label", "truncate": "end"}},
                {"id": "head_meta", "component": "Text", "props": {"text": "Workflow · 1/2 · 42s", "variant": "muted", "truncate": "end"}, "style": {"flexGrow": 1, "minWidth": 0}},
                {"id": "head_spinner", "component": "Spinner", "props": {"size": "xs"}},
            ]},
            {"id": "segments", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "gap": 4, "marginBottom": 6}, "children": [
                segment("seg_0", "100%", "$color.success"),
                segment("seg_1", "50%", "$color.primary"),
            ]},
            {"id": "rows", "component": "Trace", "props": {"size": "sm"}, "children": [
                {"id": "row_0", "component": "TraceItem", "props": {"title": "Find the red test", "icon": "trace-task-done", "description": "1 lane · 18s", "status": "done", "size": "sm"}},
                {"id": "row_1", "component": "TraceItem", "props": {"title": "Wait for the gate", "icon": "trace-task-running", "status": "running", "size": "sm", "collapsible": true, "open": true}, "children": [
                    lane("row_1_lane_0", "gate", "sonnet · 24s", "running"),
                ]},
            ]},
        ]})),
    })
}

/// The demo's messages grouped like the IDE's transcript: the viewer's own
/// out, the agent's in under the brand mark; 3 px inside a group, 12 between.
fn demo_group(rows: &mut [ChatRowInput]) {
    let layout = domain::transcript_grouping::layout();
    let mut prev: Option<String> = None;
    for (index, row) in rows.iter_mut().enumerate() {
        let ChatRowInput::Message { author, name, group, .. } = row else {
            prev = None;
            continue;
        };
        let lead = prev.as_deref() != Some(author.as_str());
        let gap = if index == 0 { 0.0 } else if lead { layout.gap_between } else { layout.gap_in_group };
        let inbound = author != "user";
        if inbound {
            *name = lead.then(|| "Assistant".to_string());
        }
        *group = Some(ChatGroup {
            side: Some(if inbound { "in" } else { "out" }.into()),
            avatar: (inbound && lead).then(|| format!("{}brand-exponential", domain::chat_document::AVATAR_ICON_PREFIX)),
            indent: inbound,
            link: None,
            gap: gap as u32,
            tail: lead,
        });
        prev = Some(author.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(page: &str, rows: Value) -> Value {
        json!({"page": page, "input": {"sessionId": "r1", "title": "Assistant", "icon": "brand-exponential", "bubbles": true, "agents": [], "agentId": null, "draft": "", "sending": false, "busy": false, "slashCommands": false, "rows": rows}, "more": false, "glyphs": {"ide:agent:a2": {"icon": "bot", "color": "#22c55e"}}})
    }

    #[test]
    fn only_the_pages_own_data_is_taken() {
        let mut chat = Chat::default();
        assert!(!chat.accept(data("chat:r9", json!([]))), "another page's reply");
        assert!(chat.accept(data(ASSISTANT_PAGE, json!([]))));
        assert!(!chat.accept(data(ASSISTANT_PAGE, json!([]))), "the same data again");
        assert_eq!(chat.root(), Some("r1"));
        assert!(!chat.more());
        let mut older = data(ASSISTANT_PAGE, json!([]));
        older["more"] = json!(true);
        assert!(chat.accept(older));
        assert_eq!(chat.chatting(0)["rows"][0]["kind"], "host", "the paging row tops the transcript while older messages exist");
        assert_eq!(chat.glyph("ide:agent:a2"), Some(("bot".into(), 0x22c55e)));
        assert!(chat.show("chat:r2"));
        assert_eq!(chat.data, Value::Null, "a new page waits for its own data");
    }

    /// A send shows at once as the person's bubble, `sending`, until the
    /// synced row with its text lands; the draft goes with it.
    #[test]
    fn a_send_shows_at_once_until_it_syncs() {
        let mut chat = Chat::default();
        chat.accept(data(ASSISTANT_PAGE, json!([{"type": "message", "id": "m1", "author": "agent", "body": "Hi", "name": null, "time": "10:00", "queued": false}])));
        chat.drafts.insert(ASSISTANT_PAGE.into(), "Ship it".into());
        chat.sent("Ship it", 1_000);
        assert_eq!(chat.draft(), "");
        let rows = chat.chatting(2_000)["rows"].clone();
        assert_eq!(rows.as_array().unwrap().len(), 2);
        assert_eq!((rows[1]["body"].as_str(), rows[1]["status"].as_str(), rows[1]["side"].as_str()), (Some("Ship it"), Some("sending"), Some("out")));
        chat.accept(data(ASSISTANT_PAGE, json!([{"type": "message", "id": "m1", "author": "agent", "body": "Hi", "name": null, "time": "10:00", "queued": false}, {"type": "message", "id": "m2", "author": "user", "body": "Ship it", "name": null, "time": "10:01", "queued": false}])));
        assert!(chat.pending.is_empty(), "the synced row replaces it");
        assert_eq!(chat.chatting(2_000)["rows"].as_array().unwrap().len(), 2);
    }

    /// The Assistant's first line: the conversation face at once.
    #[test]
    fn a_first_send_opens_the_conversation_face() {
        let mut chat = Chat::default();
        chat.accept(json!({"page": ASSISTANT_PAGE, "input": {"sessionId": null, "title": "", "icon": "", "bubbles": false, "agents": [{"id": "a0", "name": "Assistant", "icon": "brand-exponential"}], "agentId": "a0", "draft": "", "sending": false, "busy": false, "slashCommands": false, "rows": []}}));
        assert_eq!(chat.chatting(0)["face"], "home");
        chat.sent("Hello", 0);
        let chatting = chat.chatting(1);
        assert_eq!(chatting["face"], "conversation");
        assert_eq!(chatting["header"]["title"], "Assistant");
        assert_eq!(chat.chatting(PENDING_FOR_MS + 1)["face"], "home", "an unanswered send times out");
    }

    /// The drafts are per page; a draft press never touches the model.
    #[test]
    fn drafts_are_kept_per_page() {
        let mut chat = Chat::default();
        chat.drafts.insert(ASSISTANT_PAGE.into(), "half a thought".into());
        chat.show("chat:r2");
        assert_eq!(chat.draft(), "");
        chat.show(ASSISTANT_PAGE);
        assert_eq!(chat.draft(), "half a thought");
    }

    #[test]
    fn the_presses() {
        assert_eq!(press(&json!({"action": "send", "text": "hi"})), Some(Press::Send { text: "hi".into() }));
        assert_eq!(press(&json!({"action": "open", "sessionId": "s1"})), Some(Press::Open { session_id: "s1".into() }));
        assert_eq!(press(&json!({"action": "answer", "messageId": "q1", "answer": "Yes"})), Some(Press::Answer { message_id: "q1".into(), answer: "Yes".into() }));
        assert_eq!(press(&json!({"action": "stop"})), Some(Press::Stop));
        assert_eq!(press(&json!({"action": "slash", "insert": "/x"})), None);
        assert_eq!(press(&json!({})), None);
    }

    #[test]
    fn the_demo_is_a_conversation() {
        let mut chat = Chat::default();
        assert!(chat.accept(demo()));
        let chatting = chat.chatting(0);
        assert_eq!(chatting["face"], "conversation");
        assert_eq!(chatting["rows"].as_array().unwrap().len(), 7);
        let work = &chatting["rows"][4];
        assert_eq!((work["kind"].as_str(), work["id"].as_str()), (Some("host"), Some("work:t1")));
        assert_eq!(work["surface"]["root"]["children"][0]["component"], "Trace", "a work row carries the holder's surface");
    }
}
