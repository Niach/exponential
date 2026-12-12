//! `relay-ask` (#EXP-2741, transcript-grouping.json ASK INPUTS ×4): a
//! child's plan / question forwarded into its parent's chat (the
//! Assistant's agent chat) as the IDE's transcript draws it
//! ([`crate::session_chat::relay_ask_row`], the row the steer view paints
//! for such a relay): the child's avatar and name line over THE decision
//! card while it waits, the chat row once answered, and the relay's bubble
//! reading `askInput(..).text` (never the agent-only lines) when its origin
//! is not synced.

use domain::session_tree::SessionChatRow;
use domain::transcript_grouping::{SenderKind, TranscriptRowLayout, TranscriptSender, TranscriptSide};
use gpui::{div, px, App, Div, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window};
use gpui_component::{v_flex, ActiveTheme as _};

use crate::markdown::ImageCache;
use crate::session_chat::{ChatText, RelayAsk};

pub(crate) const ID: &str = "relay-ask";
pub(crate) const OWNER: &str = "EXP-2741";

const CHILD: &str = "Speed up cold start";
const CHILD_ID: &str = "specimen-child";

/// The device's prompt for a forwarded question (its text up to the
/// agent-only line, which the bubble drops).
const FORWARDED: &str = "Message from Speed up cold start (session specimen-child): Asks: Open the PR now or lazy-load the editor first?\nOptions: Open the PR | Lazy-load first (free text allowed)\nAnswer with exponential_sessions_send({sessionId: \"specimen-child\", answer: {…}}) where answer = {answers: [\"<option>\"]} or {answer: \"<text>\"} if you know it; otherwise end your turn, a person answers in the card.";

fn layout() -> TranscriptRowLayout {
    TranscriptRowLayout {
        id: "relay".into(),
        side: TranscriptSide::Other,
        sender: Some(TranscriptSender { kind: SenderKind::Session, id: CHILD_ID.into(), name: CHILD.into(), link: Some(CHILD_ID.into()) }),
        avatar: true,
        name: true,
        tail: true,
        gap: 0.,
    }
}

fn answered() -> SessionChatRow {
    match crate::specimens::entries::ask_dock::question() {
        SessionChatRow::Question { session_id, question, options, custom, multi, surface, .. } => SessionChatRow::Question {
            id: "specimen-relay-answered".into(),
            session_id,
            question,
            answer: Some(options[1].label.clone()),
            options,
            custom,
            multi,
            surface,
            answers: None,
            surface_data: None,
            answered: true,
            dismissed: None,
            elicitation: None,
            withdrawn: None,
            withdrawn_reason: None,
        },
        row => row,
    }
}

fn case(label: &'static str, body: gpui::AnyElement, cx: &App) -> Div {
    v_flex().w_full().gap_1p5().child(div().text_xs().text_color(cx.theme().muted_foreground).child(label)).child(body)
}

pub(crate) fn render(window: &mut Window, cx: &mut App) -> Div {
    let images = window.use_keyed_state("sg-relay-ask-images", cx, |_, _| ImageCache::new(None)).clone();
    let text = ChatText::default().answering(true);
    let layout = layout();
    let relay = |id: &str| RelayAsk { id: SharedString::from(id.to_string()), name: Some(CHILD.into()), link: Some(CHILD_ID.into()), answer: true };
    let waiting = crate::specimens::entries::ask_dock::plan("specimen-relay-plan");
    let plan = crate::session_chat::relay_ask_row(relay("relay-ask-plan"), &waiting, &text, &images, window, cx).unwrap_or_else(|| div().into_any_element());
    let plan = crate::session_chat::sender_row(Some(&layout), plan, cx);
    let done = crate::session_chat::relay_ask_row(relay("relay-ask-answered"), &answered(), &text, &images, window, cx).unwrap_or_else(|| div().into_any_element());
    let done = crate::session_chat::sender_row(Some(&layout), done, cx);
    // No origin synced: the relay's bubble, its text alone.
    let body = match domain::transcript_grouping::feed_input(FORWARDED) {
        Some(domain::transcript_grouping::FeedInput::Relay { body, .. }) => crate::chat_tab_transcript::relay_text(body),
        _ => String::new(),
    };
    let markdown = crate::session_chat::message_markdown(SharedString::from("relay-ask-bubble-body"), &body, &text, &images);
    let bubble = crate::session_chat::message_bubble(
        crate::session_chat::MessageBubble {
            id: SharedString::from("relay-ask-bubble"),
            body: div().w_full().min_w_0().child(markdown).into_any_element(),
            time: "17:44".into(),
            own: false,
            name: Some(CHILD.into()),
            link: Some(CHILD_ID.into()),
            status: None,
            menu: None,
            width: None,
            tail: true.into(),
        },
        cx,
    );
    let bubble = crate::session_chat::sender_row(Some(&layout), bubble, cx);
    v_flex()
        .w(px(672.))
        .gap_6()
        .text_sm()
        .child(case("A forwarded plan, waiting", plan, cx))
        .child(case("A forwarded question, answered", done, cx))
        .child(case("No origin synced", bubble, cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fallback bubble never reads the agent-only line.
    #[test]
    fn the_fallback_bubble_drops_the_agent_line() {
        let Some(domain::transcript_grouping::FeedInput::Relay { body, .. }) = domain::transcript_grouping::feed_input(FORWARDED) else {
            panic!("a relay")
        };
        let text = crate::chat_tab_transcript::relay_text(body);
        assert!(text.starts_with("Asks: Open the PR now"));
        assert!(!text.contains("Answer with"));
        assert!(matches!(answered(), SessionChatRow::Question { answered: true, .. }));
    }
}
