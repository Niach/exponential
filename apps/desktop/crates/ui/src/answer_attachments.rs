//! #EXP-2324 ATTACH ×desktop (`fixtures/decision-card.json` `$comment`
//! ATTACH, `plan-card.json` ANSWER ATTACHMENTS; web `packages/ui
//! decision-card.tsx`): a waiting card's answer text fields (a question's
//! free text, a plan question's free-text row, Review's notes) take pictures
//! and files exactly like THE composer: the trailing attach button opens the
//! picker, a paste of files stages them, a drop on the card (THE composer
//! card's drop look) stages them into the current step's field. ONE strip per
//! card ([`crate::plan_card::CardDraft::attachments`], the card's DRAFT shared
//! by the band card and the plan page, never synced) through
//! `domain::composer_attachments` ([`PendingImages`]): the same caps, kinds
//! and toasts, `[Image #N]` at the caret of the field it came through, and
//! the X renumbers EVERY field of the card. The decision uploads the strip
//! (the chat composer's team upload) and sends the ids as the answer's
//! `attachmentIds`; a failed upload is the answer's failure toast and the
//! card stays as it was. An answered card shows its `answerAttachments`
//! read-only as a message's thumbnails and file rows ([`answered_files`]).

use std::rc::Rc;

use gpui::{
    div, px, AnyElement, App, Entity, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Stateful, Styled as _, Window,
};
use gpui_component::input::{InputState, TextareaState};
use gpui_component::{Icon, Sizable as _};

use domain::decision_card::DECISION_CARD;

use crate::composer_images::{self, PendingImages, StagedFile};
use crate::icons::registry;
use crate::markdown::ImageCache;
use crate::plan_card as card;
use crate::session_chat::ChatText;

/// THE notes field's key among a card's fields (question ids never start
/// with a NUL).
pub(crate) const NOTES_KEY: &str = "\u{0}notes";

/// One answer text field of a card.
#[derive(Clone)]
pub(crate) enum AnswerField {
    /// A free-text row (single line).
    Input(Entity<InputState>),
    /// THE notes (multi-line).
    Textarea(Entity<TextareaState>),
}

impl AnswerField {
    /// The field's text and caret (bytes).
    fn draft(&self, cx: &App) -> (String, usize) {
        match self {
            Self::Input(state) => {
                let state = state.read(cx);
                (state.value().to_string(), state.cursor())
            }
            Self::Textarea(state) => {
                let state = state.read(cx);
                (state.value().to_string(), state.cursor())
            }
        }
    }

    /// Insert `text` at the caret (the field owns the caret and the undo).
    fn insert(&self, text: String, window: &mut Window, cx: &mut App) {
        match self {
            Self::Input(state) => state.update(cx, |state, cx| state.insert(text, window, cx)),
            Self::Textarea(state) => state.update(cx, |state, cx| state.insert(text, window, cx)),
        }
    }

    /// Replace the text; a FOCUSED field keeps its caret at `caret` (bytes),
    /// moved left by what the X took out before it. An unfocused one is
    /// never focused by it.
    fn assign(&self, text: String, caret: usize, window: &mut Window, cx: &mut App) {
        let position = crate::markdown::byte_offset_to_position(&text, caret);
        match self {
            Self::Input(state) => {
                let focused = state.focus_handle(cx).is_focused(window);
                state.update(cx, |state, cx| {
                    state.set_value(text, window, cx);
                    if focused {
                        state.set_cursor_position(position, window, cx);
                    }
                });
            }
            Self::Textarea(state) => {
                let focused = state.focus_handle(cx).is_focused(window);
                state.update(cx, |state, cx| {
                    state.set_value(text, window, cx);
                    if focused {
                        state.set_cursor_position(position, window, cx);
                    }
                });
            }
        }
    }
}

fn field_of(message_id: &str, key: &str, cx: &App) -> Option<AnswerField> {
    card::draft(message_id, cx)?.fields().into_iter().find(|(at, _)| at == key).map(|(_, field)| field)
}

/// Stage picked, pasted or dropped files into the card's strip
/// (`composer_attachments` `stage`): an image's `[Image #N]` lands at the
/// caret of the field `key` (none = no marker); what stays out is the
/// composer's error toast.
pub(crate) fn stage(message_id: &str, key: Option<&str>, files: Vec<StagedFile>, window: &mut Window, cx: &mut App) {
    if files.is_empty() {
        return;
    }
    // #EXP-2382: while the composer answers this card the card's strip IS
    // the composer's (a drop on the card stages there, at its caret).
    if let Some(view) = crate::answer_mode::active_view(message_id, cx) {
        view.update(cx, |this, cx| this.stage_images(files, window, cx));
        return;
    }
    let field = key.and_then(|key| field_of(message_id, key, cx));
    let (text, caret) = field.as_ref().map(|field| field.draft(cx)).unwrap_or_default();
    let outcome = card::draft_mut(message_id, cx).attachments.stage_text(files, &text, caret);
    if let (Some(field), Some((_, inserted))) = (field, outcome.inserted) {
        field.insert(inserted, window, cx);
    }
    if let Some(notice) = outcome.notice {
        crate::toast::show(crate::toast::Toast::error(notice), window, cx);
    }
    cx.refresh_windows();
}

/// The X: the entry leaves the strip and `drop` applies to EVERY text field
/// of the card (its markers leave, higher ones renumber).
pub(crate) fn remove(message_id: &str, key: u64, window: &mut Window, cx: &mut App) {
    let fields = card::draft(message_id, cx).map(card::CardDraft::fields).unwrap_or_default();
    let texts: Vec<(String, usize)> = fields.iter().map(|(_, field)| field.draft(cx)).collect();
    let results = card::draft_mut(message_id, cx).attachments.drop_texts(key, &texts);
    for ((_, field), result) in fields.into_iter().zip(results) {
        if let Some((next, caret)) = result {
            field.assign(next, caret, window, cx);
        }
    }
    cx.refresh_windows();
}

/// THE attach button of a field (`icons.attach`, ghost icon-xs, `copy.attach`):
/// the platform's picker, any file, several at once.
pub(crate) fn attach_button(message_id: &str, key: &str, cx: &App) -> AnyElement {
    let copy = &DECISION_CARD.copy;
    let (id, field) = (message_id.to_string(), key.to_string());
    crate::controls::ghost_icon_button(
        SharedString::from(format!("{}-{message_id}-{key}", DECISION_CARD.test_ids.attach)),
        Icon::new(registry::UI_ATTACH).xsmall(),
        cx,
    )
    .size(px(24.))
    .tooltip(copy.attach.clone())
    .accessibility_label(copy.attach.clone())
    .on_click(move |_, window, cx| {
        cx.stop_propagation();
        pick(id.clone(), field.clone(), window, cx);
    })
    .into_any_element()
}

/// The picker (no type filter), staged into the field `key`.
fn pick(message_id: String, key: String, window: &mut Window, cx: &mut App) {
    let receiver = crate::file_picker::prompt_for_paths(cx, gpui::PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some(DECISION_CARD.copy.attach.clone().into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let read: Vec<StagedFile> = paths.iter().filter_map(|path| composer_images::read_pick(path)).collect();
            let _ = cx.update(|window, cx| stage(&message_id, Some(&key), read, window, cx));
        })
        .detach();
}

/// A field's wrapper: a paste carrying files (a screenshot, a Finder copy)
/// stages them at its caret; text pastes fall through to the field.
pub(crate) fn pastes_files(el: Stateful<gpui::Div>, message_id: &str, key: &str) -> Stateful<gpui::Div> {
    let (id, field) = (message_id.to_string(), key.to_string());
    el.capture_action(move |_: &gpui_component::input::Paste, window, cx| {
        let files = composer_images::clipboard_images(cx);
        if files.is_empty() {
            return;
        }
        cx.stop_propagation();
        stage(&id, Some(&field), files, window, cx);
    })
}

/// THE card as a drop target: THE composer card's drop look while files
/// hover it; a drop stages into `key` (the current step's field).
pub(crate) fn drop_target(el: Stateful<gpui::Div>, message_id: &str, key: Option<String>) -> Stateful<gpui::Div> {
    let id = message_id.to_string();
    crate::composer::file_drop_target(el, move |paths, window, cx| {
        stage(&id, key.as_deref(), composer_images::dropped_files(paths), window, cx);
    })
}

/// THE strip (the composer's: thumbnails + file tiles, each with its X),
/// drawn only while it holds something.
pub(crate) fn strip(message_id: &str, cx: &App) -> Option<AnyElement> {
    let draft = card::draft(message_id, cx)?;
    if draft.attachments.is_empty() {
        return None;
    }
    let sending = crate::session_chat::answering(message_id, cx);
    let id = message_id.to_string();
    let on_remove: composer_images::RemoveHandler = Rc::new(move |key, window, cx| remove(&id, key, window, cx));
    Some(
        div()
            .id(SharedString::from(format!("{}-{message_id}", DECISION_CARD.test_ids.attachments)))
            .w_full()
            .min_w_0()
            .child(draft.attachments.strip("decision-attachment", sending, on_remove, cx))
            .into_any_element(),
    )
}

/// The field a drop on the card stages into: the current step's free-text
/// row (`question`, when it offers one) or Review's notes.
pub(crate) fn step_field(message_id: &str, question: Option<&str>, review: bool, cx: &App) -> Option<String> {
    let key = if review { NOTES_KEY.to_string() } else { question?.to_string() };
    field_of(message_id, &key, cx).map(|_| key)
}

/// THE decision with the strip: uploads it (the chat composer's team route,
/// sequential and idempotent, a retry uploads only the rest), then
/// [`crate::session_chat::answer_card`] with the ids in strip order. A card
/// without a strip answers at once.
pub(crate) fn answer(mut input: api::sessions::AnswerInput, cx: &mut App) {
    let message_id = input.message_id.clone();
    let jobs = card::draft(&message_id, cx).map(|draft| draft.attachments.jobs()).unwrap_or_default();
    if jobs.is_empty() || input.dismissed == Some(true) {
        crate::session_chat::answer_card(input, cx);
        return;
    }
    let (Some(team_id), Some(transport)) = (team_of(&message_id, cx), crate::queries::attachment_transport(cx)) else {
        crate::action_error::failed_action("answer", "the question", None, cx);
        return;
    };
    if !crate::session_chat::hold_answering(&message_id, cx) {
        return;
    }
    cx.spawn(async move |cx| {
        let uploaded = cx
            .background_executor()
            .spawn(async move {
                composer_images::upload_all(jobs, |filename, content_type, bytes| {
                    transport.upload_team_session_file(&team_id, filename, content_type, bytes)
                })
            })
            .await;
        let _ = cx.update(|cx| {
            crate::session_chat::release_answering(&message_id, cx);
            match uploaded {
                Ok(resolved) => {
                    card::draft_mut(&message_id, cx).attachments.note_uploaded(&resolved);
                    input.attachment_ids = Some(resolved.into_iter().map(|(_, id, _)| id).collect());
                    crate::session_chat::answer_card(input, cx);
                }
                Err((resolved, error)) => {
                    // What landed stays landed: a retry uploads the rest.
                    card::draft_mut(&message_id, cx).attachments.note_uploaded(&resolved);
                    log::warn!("[chat] answer upload failed: {error}");
                    crate::action_error::failed_action("answer", "the question", None, cx);
                }
            }
        });
    })
    .detach();
}

/// The team the card's session uploads into.
fn team_of(message_id: &str, cx: &App) -> Option<String> {
    let store = sync::Store::try_global(cx)?;
    let session_id = store.collections().messages.read(cx).get(message_id)?.session_id.clone();
    crate::session_data::session(&session_id, cx)?.team_id
}

/// The synced card's `answerAttachments` as the message's attachment block
/// (`domain::plan_card::answer_attachment_block`); empty = none.
pub(crate) fn answered_block(message_id: &str, cx: &App) -> String {
    sync::Store::try_global(cx)
        .and_then(|store| store.collections().messages.read(cx).get(message_id).and_then(|message| message.card.clone()))
        .map(|card| domain::plan_card::answer_attachment_block(&card))
        .unwrap_or_default()
}

/// A closed card's `answerAttachments` under its answer: THE inline
/// thumbnails (a press opens the lightbox) and THE file rows of a message,
/// read-only; `None` when it carried none.
pub(crate) fn answered_files(message_id: &str, text: &ChatText, images: &Entity<ImageCache>, cx: &App) -> Option<AnyElement> {
    let block = answered_block(message_id, cx);
    (!block.is_empty()).then(|| {
        let view = crate::session_chat::message_markdown(SharedString::from(format!("answer-files-{message_id}")), &block, text, images);
        div().mt_2().w_full().min_w_0().child(view).into_any_element()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, content_type: &str) -> StagedFile {
        (name.to_string(), content_type.to_string(), vec![1u8; 3])
    }

    /// #EXP-2324: ONE strip per card: markers count from it whichever field
    /// they went into, and an X renumbers EVERY field.
    #[test]
    fn one_strip_numbers_and_renumbers_every_field() {
        let mut strip = PendingImages::default();
        let first = strip.stage_text(vec![entry("a.png", "image/png")], "Like", 4);
        assert_eq!(first.text, "Like [Image #1]");
        let second = strip.stage_text(vec![entry("spec.pdf", "application/pdf"), entry("b.png", "image/png")], "", 0);
        assert_eq!(second.text, "[Image #2]", "the notes' marker counts from the card's strip");
        let keys: Vec<u64> = strip.items().iter().map(|item| item.key).collect();
        let results = strip.drop_texts(keys[0], &[(first.text.clone(), 15), ("[Image #2] see".to_string(), 0)]);
        assert_eq!(results, vec![Some(("Like".to_string(), 4)), Some(("[Image #1] see".to_string(), 0))]);
        assert_eq!(strip.len(), 2);
        let results = strip.drop_texts(keys[1], &[("Like".to_string(), 4)]);
        assert_eq!(results, vec![None], "a file's X leaves the text");
        assert_eq!(strip.drop_texts(99, &[("x".to_string(), 0)]), vec![None]);
    }
}
