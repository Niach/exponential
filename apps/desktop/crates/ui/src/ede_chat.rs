//! #EDE-360: the chat eDE's shell draws (`apps/ede/ui/chat.express`, the
//! model `uicore_model::chat`) over THIS store. The holder resolves one chat
//! page: `assistant` (the member's Assistant conversation, #EDE-306: never a
//! Local desktop's agent) or `chat:<root>` (any root's transcript, the same
//! document), into the chat model's input the way the domain builds every
//! chat (session-chat.json → `domain::chat_document`: rows, the transcript's
//! grouping, Express blocks), plus what the shell paints itself: the agents'
//! glyphs (`ide:agent:<id>`) and whether older messages exist (`more`).
//!
//! The shell long-polls the page it shows on the session bus and sends its
//! presses back (send, stop, answer, earlier, card); bodies reach it already
//! opened (the holder holds the tree keys), and the draft never leaves the
//! shell (the document owns `/chat/draft`).

use std::collections::HashMap;

use api::bus::DocEvent;
use domain::rows::{MessageRow, SessionRow};
use domain::transcript_grouping::{SenderKind, TranscriptAgent, TranscriptChat, TranscriptInput, TranscriptMember, TranscriptSender};
use gpui::{App, AppContext as _, Context, Entity, Subscription};
use serde_json::{json, Value};
use sync::Store;
use uicore_model::chat::{ChatAgentInput, ChatInput, ChatMark};

/// The member's Assistant conversation.
pub(crate) const ASSISTANT_PAGE: &str = "assistant";
/// A root's transcript: `chat:<root id>`.
pub(crate) const CHAT_PREFIX: &str = "chat:";

/// The brand mark: the viewer's Assistant (the IDE's agent row draws it).
pub(crate) const ASSISTANT_ICON: &str = "brand-exponential";
/// A team agent's icon as the documents name it (`shell_regions`' rail
/// name), painted by the shell from `glyphs`.
pub(crate) const AGENT_ICON_PREFIX: &str = "ide:agent:";
/// The muted session avatar's glyph (the IDE's `session_avatar`).
const SESSION_AVATAR_ICON: &str = "coding-assistant";
/// A person without a picture.
const MEMBER_AVATAR_ICON: &str = "user";

/// Whether `page` names a chat this module serves.
pub(crate) fn is_chat_page(page: &str) -> bool {
    page == ASSISTANT_PAGE || page.strip_prefix(CHAT_PREFIX).is_some_and(|root| !root.is_empty())
}

/// The root `page` shows now (`None` = the Assistant before its first
/// message, or no Assistant).
pub(crate) fn page_root(page: &str, cx: &mut App) -> Option<String> {
    if let Some(root) = page.strip_prefix(CHAT_PREFIX) {
        return Some(root.to_string());
    }
    let assistant = crate::session_bus::member_assistant_id(cx)?;
    crate::session_data::my_conversation(&assistant, cx).map(|root| root.id)
}

/// The page's data: `{page, input, more, glyphs, assistant}` (`input` =
/// the chat model's [`ChatInput`]; `assistant` = the member's Assistant
/// agent id, `null` without one).
pub(crate) fn gather(page: &str, cx: &mut App) -> Value {
    let assistant = crate::session_bus::member_assistant_id(cx).and_then(|id| crate::session_data::agent_def(&id, cx));
    let root = page_root(page, cx).and_then(|id| crate::session_data::session(&id, cx));
    let mut glyphs = serde_json::Map::new();
    let mut input = ChatInput::default();
    if let Some(agent) = assistant.as_ref().filter(|_| page == ASSISTANT_PAGE) {
        let name = agent.name.clone().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| "Assistant".into());
        input.agents = vec![ChatAgentInput { id: agent.id.clone(), name, icon: ASSISTANT_ICON.into() }];
        input.agent_id = Some(agent.id.clone());
    }
    let mut more = false;
    if let Some(root) = root.as_ref() {
        more = crate::chat_window::chat_messages(&root.id, cx).more;
        chat_of(root, &mut input, &mut glyphs, cx);
    }
    json!({
        "page": page,
        "input": serde_json::to_value(&input).unwrap_or(Value::Null),
        "more": more,
        "glyphs": glyphs,
        "assistant": assistant.map(|agent| agent.id),
    })
}

/// The root's chat as the domain builds it, into `input`.
fn chat_of(root: &SessionRow, input: &mut ChatInput, glyphs: &mut serde_json::Map<String, Value>, cx: &mut App) {
    let Some((view, messages)) = crate::session_data::chat_view_and_messages(&root.id, None, crate::session_data::now_ms(), false, cx) else {
        return;
    };
    let viewer = crate::queries::active_account(cx).map(|account| account.user_id).filter(|id| !id.is_empty());
    let Some(store) = Store::try_global(cx) else { return };
    let collections = store.collections().clone();
    let users = collections.users.read(cx);
    let agents = collections.agents.read(cx);
    let name_of = |id: Option<&str>| -> Option<String> {
        let user = users.get(id?)?;
        user.name.clone().filter(|name| !name.trim().is_empty()).or_else(|| user.email.clone().filter(|email| !email.is_empty()))
    };
    // The chat's agent (a conversation's, a team agent's group chat).
    let agent = root.agent_id.as_deref().and_then(|id| agents.get(id));
    let agent_icon = |def: &domain::rows::AgentDefRow| if def.is_assistant() { ASSISTANT_ICON.to_string() } else { format!("{AGENT_ICON_PREFIX}{}", def.id) };
    if let Some(agent) = agent {
        if !input.agents.iter().any(|known| known.id == agent.id) {
            let name = agent.name.clone().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| "Agent".into());
            input.agents.push(ChatAgentInput { id: agent.id.clone(), name, icon: agent_icon(agent) });
        }
    }
    input.session_id = Some(root.id.clone());
    input.icon = agent.map(agent_icon).unwrap_or_default();
    input.title = match agent {
        Some(agent) => agent.name.clone().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| view.title.clone()),
        None => view.title.clone(),
    };
    input.bubbles = domain::session_tree::chat_mode(root.agent_id.as_deref()) == domain::session_tree::ChatMode::Bubbles;
    input.busy = view.busy;
    input.marks = domain::chats::chat_marks(root.shared, root.seal_epoch)
        .into_iter()
        .map(|mark| ChatMark { icon: mark.concept().into(), label: mark.label().into(), test_id: mark.test_id().into() })
        .collect();
    let by_id: HashMap<&str, &MessageRow> = messages.iter().map(|message| (message.id.as_str(), message)).collect();
    input.rows = domain::chat_document::rows(&view.rows, &by_id, |id| name_of(id), viewer.as_deref());
    // #EDE-65 lane O: the IDE transcript's grouping (avatars, names, gaps).
    let mut members: Vec<TranscriptMember> = Vec::new();
    for message in messages.iter() {
        if let Some(id) = message.author_id.as_deref().filter(|id| !members.iter().any(|member| member.id == *id)) {
            members.push(TranscriptMember { id: id.to_string(), name: name_of(Some(id)).unwrap_or_else(|| "Someone".into()) });
        }
    }
    let transcript = TranscriptInput {
        viewer_id: viewer.clone(),
        chat: TranscriptChat { session_id: root.id.clone(), title: view.title.clone(), agent_id: root.agent_id.clone(), ..Default::default() },
        members,
        agents: input.agents.iter().map(|agent| TranscriptAgent { id: agent.id.clone(), name: agent.name.clone() }).collect(),
        ..Default::default()
    };
    let avatar = |sender: &TranscriptSender| -> Option<String> {
        let icon = match sender.kind {
            SenderKind::Agent => agents.get(&sender.id).map(agent_icon).unwrap_or_else(|| format!("{AGENT_ICON_PREFIX}{}", sender.id)),
            SenderKind::Session => SESSION_AVATAR_ICON.into(),
            SenderKind::Member => MEMBER_AVATAR_ICON.into(),
        };
        Some(format!("{}{icon}", domain::chat_document::AVATAR_ICON_PREFIX))
    };
    domain::chat_document::group(&mut input.rows, &view.rows, transcript, avatar);
    // #EXP-2077: an agent's row with Express blocks = its segments.
    input.rows = domain::chat_document::express(std::mem::take(&mut input.rows), &view.rows, &mut crate::ede_chat_express::split);
    // The team agents' glyphs the rows name (the Assistant wears the brand mark).
    let defaults = &domain::session_tree::CHATS_LIST.agent_defaults;
    for def in agents.iter().filter(|def| !def.is_assistant() && def.team_id == root.team_id) {
        let icon = def.icon.clone().filter(|icon| !icon.is_empty()).unwrap_or_else(|| defaults.icon.clone());
        let color = def.color.clone().filter(|color| color.starts_with('#') && color.len() == 7).unwrap_or_else(|| defaults.color.clone());
        glyphs.insert(format!("{AGENT_ICON_PREFIX}{}", def.id), json!({"icon": icon, "color": color}));
    }
}

/// #EDE-360: the person's text into the page's chat, as its composer sends
/// it: the open root (`sessions.send({sessionId})`), else the member's
/// Assistant (`sessions.send({agentId})`, its conversation is created).
pub(crate) fn send_text(page: &str, text: &str, cx: &mut App) -> Result<(), String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("nothing to send".into());
    }
    match page_root(page, cx) {
        Some(root) => crate::chat_actions::send_text(&root, &text, cx),
        None if page == ASSISTANT_PAGE => {
            let assistant = crate::session_bus::member_assistant_id(cx).ok_or_else(|| "no Assistant".to_string())?;
            crate::chat_actions::send_to_agent(&assistant, &text, cx);
        }
        None => return Err(format!("no chat {page}")),
    }
    Ok(())
}

/// #EDE-360: the header's New chat on the Assistant: its `…` New
/// conversation (`menuSends.newConversation` through THE send path).
pub(crate) fn new_conversation(cx: &mut App) -> Result<(), String> {
    let assistant = crate::session_bus::member_assistant_id(cx).ok_or_else(|| "no Assistant".to_string())?;
    let line = domain::session_screen::SESSION_SCREEN.menu_sends.new_conversation.clone();
    crate::chat_actions::send_to_agent(&assistant, &line, cx);
    Ok(())
}

/// #EDE-360: the shell scrolled to the top of the page's chat: one window
/// step more (`chat_window::load_earlier`); the publisher follows.
pub(crate) fn earlier(page: &str, cx: &mut App) -> Result<(), String> {
    let root = page_root(page, cx).ok_or_else(|| "no chat yet".to_string())?;
    if crate::chat_window::load_earlier(&root, cx) {
        Ok(())
    } else {
        Err("no older messages".into())
    }
}

/// #EDE-360: an Embed's inner event on chat row `message_id` (a card, an
/// Express block's surface): ONE person message into its session
/// (chat-express.json ACTIONS, the IDE's `send_surface_action`).
pub(crate) fn card(page: &str, message_id: &str, event: &Value, cx: &mut App) -> Result<(), String> {
    let root = page_root(page, cx).ok_or_else(|| "no chat yet".to_string())?;
    let (view, _) = crate::session_data::chat_view_and_messages(&root, None, crate::session_data::now_ms(), false, cx).ok_or_else(|| "the chat has not synced".to_string())?;
    match domain::chat_document::card_reply(&view.rows, &root, message_id, event["name"].as_str(), event.get("context"), event.get("userMessage")) {
        Some(domain::chat_document::CardReply::Send { session_id, text, card }) => {
            let card = serde_json::to_value(&card).map_err(|e| e.to_string())?;
            crate::chat_actions::send_card(&session_id, Some(text).filter(|text| !text.trim().is_empty()), card, cx);
            Ok(())
        }
        Some(domain::chat_document::CardReply::TooLarge) => Err(domain::chat_express::CHAT_EXPRESS.copy.action_too_large.clone()),
        None => Err("nothing to send".into()),
    }
}

// ---- The page on the holder bus (#EDE-359's `ede_docs`) ----

/// Rebuilds the page on every synced change (the messages a page read
/// lands, a session working, a card answered).
struct Watch {
    _subscriptions: Vec<Subscription>,
}

/// The chat page `key`, headless: its document is `{root: null, data}`
/// (the shell draws `chat.express` itself).
pub(crate) struct ChatPage {
    key: String,
    _watch: Option<Entity<Watch>>,
}

/// `ede_docs::open`'s arm for `assistant` / `chat:<root>`.
pub(crate) fn open(key: &str, changed: crate::ede_docs::Changed, cx: &mut App) -> Option<Box<dyn crate::ede_docs::DocPage>> {
    if !is_chat_page(key) {
        return None;
    }
    let store = Store::try_global(cx).map(|store| (store.collections().clone(), store.state()));
    let watch = store.map(|(collections, state)| {
        cx.new(|cx: &mut Context<Watch>| {
            let on_change = {
                let changed = changed.clone();
                move |_: &mut Watch, cx: &mut Context<Watch>| changed(cx)
            };
            let mut subscriptions = collections.observe_all_with(cx, on_change.clone());
            subscriptions.push(cx.observe(&state, move |this: &mut Watch, _, cx| on_change(this, cx)));
            Watch { _subscriptions: subscriptions }
        })
    });
    Some(Box::new(ChatPage { key: key.to_string(), _watch: watch }))
}

impl crate::ede_docs::DocPage for ChatPage {
    fn doc(&self, cx: &mut App) -> Value {
        if crate::queries::active_account(cx).is_none() {
            return Value::Null;
        }
        let _span = tracing::trace_span!("ede.chat").entered();
        json!({"root": null, "data": gather(&self.key, cx)})
    }

    fn event(&self, event: DocEvent, cx: &mut App) -> Result<(), String> {
        act(&self.key, event, cx)
    }
}

/// One press of the page (`send {text}`, `stop`, `answer {messageId,
/// answer}`, `earlier`, `new`, `card {messageId, name, context,
/// userMessage?}`), as the app's own chat does it.
fn act(key: &str, event: DocEvent, cx: &mut App) -> Result<(), String> {
    let DocEvent::Action { name, context, .. } = event else { return Err("a chat page takes actions only".into()) };
    let text = |field: &str| context[field].as_str().unwrap_or("").to_string();
    match name.as_str() {
        "send" => send_text(key, &text("text"), cx),
        "stop" => {
            let root = page_root(key, cx).ok_or_else(|| "no chat yet".to_string())?;
            crate::session_bus::stop(&root, cx)
        }
        "answer" => {
            let answer = text("answer");
            let input = api::sessions::AnswerInput { answers: Some(json!([answer])), message_id: text("messageId"), answer: Some(answer), ..Default::default() };
            crate::session_bus::answer(input, cx)
        }
        "earlier" => earlier(key, cx),
        "new" => new_conversation(cx),
        "card" => card(key, &text("messageId"), &context, cx),
        other => Err(format!("no chat action {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_it_serves() {
        assert!(is_chat_page("assistant"));
        assert!(is_chat_page("chat:r1"));
        assert!(!is_chat_page("chat:"));
        assert!(!is_chat_page("board:b1"));
    }
}
