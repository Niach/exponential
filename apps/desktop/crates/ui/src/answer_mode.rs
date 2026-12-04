//! #EXP-2382 ANSWER MODE ×desktop (`fixtures/decision-card.json` `$comment`,
//! its first paragraph): a waiting card's answer text fields (a question's
//! free-text row, a plan question's, Review's notes) are ONE tap row each in
//! the card ([`crate::decision_card::answer_row`]); a tap (or a key typed
//! while the card has focus) puts THE session composer under the band into
//! answer mode for that field ([`request`] → the session view holding the
//! card in its band picks it up, `SteerSessionView::enter_answer`). The
//! composer itself does the rest (chat_tab_composer.rs): the answering chip,
//! the field's draft in its own field, the "+" = composer-menu.json surface
//! `answer`, the card's strip as its strip; the chat's draft and strip set
//! aside and restored.
//!
//! Host state, never synced: the pending request and the field each view
//! is answering.

use std::collections::HashMap;

use gpui::{App, WeakEntity};

use crate::steer_viewer::SteerSessionView;

/// A tap row (or a typed key) asked THE composer to answer `key` of the
/// card `message_id`; `typed` = the key that started it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnswerRequest {
    pub message_id: String,
    pub key: String,
    pub typed: Option<String>,
}

#[derive(Default)]
struct AnswerModes {
    pending: Option<AnswerRequest>,
    /// Card → (the field being answered, the view whose composer answers it).
    active: HashMap<String, (String, WeakEntity<SteerSessionView>)>,
    /// Each open card's focus: a key typed while it has it starts answering
    /// the current step's field.
    focus: HashMap<String, gpui::FocusHandle>,
}

impl gpui::Global for AnswerModes {}

/// Ask the composer holding `message_id`'s card to answer its field `key`.
pub(crate) fn request(message_id: &str, key: &str, typed: Option<String>, cx: &mut App) {
    cx.default_global::<AnswerModes>().pending = Some(AnswerRequest { message_id: message_id.to_string(), key: key.to_string(), typed });
    cx.refresh_windows();
}

/// The pending request, taken by the view whose band holds its card
/// (`holds` = that view's band asks).
pub(crate) fn take_request(holds: impl Fn(&str) -> bool, cx: &mut App) -> Option<AnswerRequest> {
    let pending = cx.try_global::<AnswerModes>()?.pending.as_ref()?;
    if !holds(&pending.message_id) {
        return None;
    }
    cx.global_mut::<AnswerModes>().pending.take()
}

/// The composer of `view` answers `key` of `message_id` (or nothing).
pub(crate) fn set_active(message_id: &str, key: &str, view: WeakEntity<SteerSessionView>, cx: &mut App) {
    cx.default_global::<AnswerModes>().active.insert(message_id.to_string(), (key.to_string(), view));
    cx.refresh_windows();
}

pub(crate) fn clear_active(message_id: &str, cx: &mut App) {
    if cx.try_global::<AnswerModes>().is_some_and(|modes| modes.active.contains_key(message_id)) {
        cx.global_mut::<AnswerModes>().active.remove(message_id);
        cx.refresh_windows();
    }
}

/// The field of `message_id` the composer answers now.
pub(crate) fn active_key(message_id: &str, cx: &App) -> Option<String> {
    let (key, view) = cx.try_global::<AnswerModes>()?.active.get(message_id)?;
    view.upgrade().is_some().then(|| key.clone())
}

/// The view whose composer answers `message_id` now: a drop on the card
/// stages into ITS strip (the card's, while answering).
pub(crate) fn active_view(message_id: &str, cx: &App) -> Option<gpui::Entity<SteerSessionView>> {
    cx.try_global::<AnswerModes>()?.active.get(message_id)?.1.upgrade()
}

/// The open card `message_id`'s focus handle (made once).
pub(crate) fn card_focus(message_id: &str, cx: &mut App) -> gpui::FocusHandle {
    if let Some(handle) = cx.try_global::<AnswerModes>().and_then(|modes| modes.focus.get(message_id)) {
        return handle.clone();
    }
    let handle = cx.focus_handle();
    cx.default_global::<AnswerModes>().focus.insert(message_id.to_string(), handle.clone());
    handle
}

/// A key typed on a focused card: its text when it is one (no command
/// modifier), the composer then answers with it.
pub(crate) fn typed_text(keystroke: &gpui::Keystroke) -> Option<String> {
    let modifiers = keystroke.modifiers;
    if modifiers.control || modifiers.platform || modifiers.alt || modifiers.function {
        return None;
    }
    keystroke.key_char.clone().filter(|text| !text.is_empty() && text.chars().all(|ch| !ch.is_control()))
}

/// A decision on the card (Send answer, Approve, Request changes) while the
/// composer answers it: the composer leaves answer mode first, handing the
/// text and the strip back to the card's draft the decision reads.
pub(crate) fn release(message_id: &str, window: &mut gpui::Window, cx: &mut App) {
    if let Some(view) = active_view(message_id, cx) {
        view.update(cx, |this, cx| this.leave_answer(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request waits for the view holding its card; another view's band
    /// leaves it.
    #[gpui::test]
    fn a_request_goes_to_the_view_holding_the_card(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            request("m1", "q1", Some("a".into()), cx);
            assert_eq!(take_request(|id| id == "other", cx), None);
            let taken = take_request(|id| id == "m1", cx).expect("taken");
            assert_eq!(taken, AnswerRequest { message_id: "m1".into(), key: "q1".into(), typed: Some("a".into()) });
            assert_eq!(take_request(|_| true, cx), None, "taken once");
            assert_eq!(active_key("m1", cx), None);
        });
    }
}
