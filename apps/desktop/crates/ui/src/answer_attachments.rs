//! #EXP-2324 ATTACH ×desktop (`fixtures/decision-card.json` `$comment`
//! ATTACH, `plan-card.json` ANSWER ATTACHMENTS; web `packages/ui
//! decision-card.tsx`): a waiting card's answer text fields (a question's
//! free text, a plan question's free-text row, Review's notes) take pictures
//! and files exactly like THE composer: the trailing attach button opens the
//! picker, a paste of files stages them, a drop on the card (THE composer
//! card's drop look) stages them into the current step's field. ONE strip per
//! card ([`crate::plan_card::CardDraft::attachments`], the card's DRAFT shared
//! by the band card and the plan page, never synced) through
//! `domain::composer_attachments` ([`PendingImages`]): the answer's own caps
//! (`plan_card::answer_attachment_caps`, four of each; #EXP-2900), the same kinds
//! and toasts, `[Image #N]` at the caret of the field it came through, and
//! the X renumbers EVERY field of the card. The decision uploads the strip
//! (the chat composer's team upload) and sends the ids as the answer's
//! `attachmentIds`; a failed upload is the answer's failure toast and the
//! card stays as it was. An answered card shows its `answerAttachments`
//! read-only as a message's thumbnails and file rows ([`answered_files`]).

use std::rc::Rc;

use gpui::{
    px, AnyElement, App, Entity, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Stateful, Styled as _, Window,
};
use gpui_component::input::TextareaState;
use gpui_component::{Icon, Sizable as _};

use domain::decision_card::DECISION_CARD;

use domain::annotation::ANNOTATION;

use crate::annotator::{AnnotateResult, AnnotateTarget, StagedAnnotation};
use crate::composer_images::{self, PendingImages, StagedFile};
use crate::icons::registry;
use crate::markdown::ImageCache;
use crate::plan_card as card;
use crate::session_chat::ChatText;

/// THE notes field's key among a card's fields (question ids never start
/// with a NUL).
pub(crate) const NOTES_KEY: &str = "\u{0}notes";

/// One answer text field of a card (#EXP-2550: every one multi-line).
type AnswerField = Entity<TextareaState>;

/// The field's text and caret (bytes).
fn field_draft(field: &AnswerField, cx: &App) -> (String, usize) {
    let state = field.read(cx);
    (state.value().to_string(), state.cursor())
}

/// Replace the text; a FOCUSED field keeps its caret at `caret` (bytes),
/// moved left by what the X took out before it. An unfocused one is never
/// focused by it.
fn assign(field: &AnswerField, text: String, caret: usize, window: &mut Window, cx: &mut App) {
    let position = crate::markdown::byte_offset_to_position(&text, caret);
    let focused = field.focus_handle(cx).is_focused(window);
    field.update(cx, |state, cx| {
        state.set_value(text, window, cx);
        if focused {
            state.set_cursor_position(position, window, cx);
        }
    });
}

fn field_of(message_id: &str, key: &str, cx: &App) -> Option<AnswerField> {
    card::field_state(message_id, key, cx)
}

/// Stage picked, pasted or dropped files into the card's strip
/// (`composer_attachments` `stage`): an image's `[Image #N]` lands at the
/// caret of the field `key` (none = no marker); what stays out is the
/// composer's error toast.
pub(crate) fn stage(message_id: &str, key: Option<&str>, files: Vec<StagedFile>, window: &mut Window, cx: &mut App) {
    if files.is_empty() {
        return;
    }
    let field = key.and_then(|key| field_of(message_id, key, cx));
    let (text, caret) = field.as_ref().map(|field| field_draft(field, cx)).unwrap_or_default();
    let caps = domain::plan_card::answer_attachment_caps();
    let outcome = card::draft_mut(message_id, cx).attachments.stage_text_within(files, &text, caret, caps);
    if let (Some(field), Some((_, inserted))) = (field, outcome.inserted) {
        field.update(cx, |state, cx| state.insert(inserted, window, cx));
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
    let texts: Vec<(String, usize)> = fields.iter().map(|(_, field)| field_draft(field, cx)).collect();
    let draft = card::draft_mut(message_id, cx);
    draft.annotations.retain(|annotation| annotation.key != key);
    let results = draft.attachments.drop_texts(key, &texts);
    for ((_, field), result) in fields.into_iter().zip(results) {
        if let Some((next, caret)) = result {
            assign(&field, next, caret, window, cx);
        }
    }
    cx.refresh_windows();
}

/// THE attach button of a field (`icons.attach`, ghost icon-xs, `copy.attach`):
/// the platform's picker, any file, several at once.
pub(crate) fn attach_button(message_id: &str, key: &str, cx: &App) -> AnyElement {
    let copy = &DECISION_CARD.copy;
    let (id, field) = (message_id.to_string(), key.to_string());
    let selector = format!("{}-{message_id}-{key}", DECISION_CARD.test_ids.attach);
    crate::controls::ghost_icon_button(SharedString::from(selector.clone()), Icon::new(registry::UI_ATTACH).xsmall(), cx)
        .debug_selector(move || selector)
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
    // #EXP-2740: a drawing wears the badge; a press reopens it.
    let annotated: Vec<u64> = draft.annotations.iter().map(|annotation| annotation.key).collect();
    let id = message_id.to_string();
    let on_open: composer_images::RemoveHandler = Rc::new(move |key, window, cx| reopen(&id, key, window, cx));
    let notes: Vec<AnyElement> = draft
        .annotations
        .iter()
        .filter_map(|annotation| crate::annotator::notes_list(format!("decision-annotation-notes-{}", annotation.key), &annotation.marks, cx))
        .collect();
    Some(
        gpui_component::v_flex()
            .id(SharedString::from(format!("{}-{message_id}", DECISION_CARD.test_ids.attachments)))
            .w_full()
            .min_w_0()
            .gap_2()
            .child(draft.attachments.strip_annotated("decision-attachment", sending, on_remove, &annotated, (!sending).then_some(on_open), cx))
            .children(notes)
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
                    let draft = card::draft_mut(&message_id, cx);
                    draft.attachments.note_uploaded(&resolved);
                    // #EXP-2740: the strip's drawings, by their uploaded ids.
                    let annotations: Vec<serde_json::Value> = draft
                        .annotations
                        .iter()
                        .filter_map(|staged| {
                            let (_, id, _) = resolved.iter().find(|(key, _, _)| *key == staged.key)?;
                            serde_json::to_value(domain::annotation::Annotation {
                                attachment_id: id.clone(),
                                source: staged.source.clone(),
                                width: staged.width,
                                height: staged.height,
                                marks: staged.marks.clone(),
                            })
                            .ok()
                        })
                        .collect();
                    input.annotations = (!annotations.is_empty()).then_some(annotations);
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
        // #EXP-2740 (annotation.json CLOSED CARD): each drawing's notes
        // under the answer's pictures.
        let notes: Vec<AnyElement> = answered_annotations(message_id, cx)
            .iter()
            .filter_map(|annotation| {
                crate::annotator::notes_list(format!("{}-{}", ANNOTATION.test_ids.closed, annotation.attachment_id), &annotation.marks, cx)
            })
            .collect();
        gpui_component::v_flex().mt_2().gap_2().w_full().min_w_0().child(view).children(notes).into_any_element()
    })
}

/// The synced card's `answerAnnotations` (none = none or unreadable).
fn answered_annotations(message_id: &str, cx: &App) -> Vec<domain::annotation::Annotation> {
    sync::Store::try_global(cx)
        .and_then(|store| store.collections().messages.read(cx).get(message_id).and_then(|message| message.card.clone()))
        .map(|card| domain::annotation::read_annotations(card.get("answerAnnotations")))
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// #EXP-2740 ANNOTATE (annotation.json)
// ---------------------------------------------------------------------------

/// The annotate target of a card picture at `src` while the card waits
/// (`interactive`); `None` = no Annotate (not an attachment, not
/// answerable now). A drawing already staged for the picture continues.
pub(crate) fn annotate_target(message_id: &str, field: Option<String>, src: &str, interactive: bool, cx: &App) -> Option<AnnotateTarget> {
    if !interactive {
        return None;
    }
    let id = crate::annotator::source_id(src)?;
    let label = picture_label(message_id, &id, cx);
    let staged = card::draft(message_id, cx).and_then(|draft| draft.annotations.iter().find(|a| a.source.attachment_id == id).cloned());
    let url = format!("/api/attachments/{id}");
    let (message, source) = (message_id.to_string(), domain::annotation::Source { attachment_id: id, label: label.clone() });
    let staged_url = url.clone();
    Some(AnnotateTarget {
        url,
        label,
        marks: staged.map(|staged| staged.marks).unwrap_or_default(),
        on_done: Rc::new(move |result: AnnotateResult, window: &mut Window, cx: &mut App| stage_annotation(&message, field.as_deref(), source.clone(), staged_url.clone(), result, window, cx)),
    })
}

/// The plan picture's label (card `pictures`), else none.
fn picture_label(message_id: &str, attachment_id: &str, cx: &App) -> Option<String> {
    let card = sync::Store::try_global(cx)?.collections().messages.read(cx).get(message_id)?.card.clone()?;
    card.get("pictures")?
        .as_array()?
        .iter()
        .find(|picture| picture.get("attachmentId").and_then(serde_json::Value::as_str) == Some(attachment_id))
        .and_then(|picture| picture.get("label").and_then(serde_json::Value::as_str))
        .map(str::to_owned)
}

/// Add to answer: the PNG into the card's strip (its `[Image #N]` at the
/// step field's caret), or IN PLACE of the picture's earlier drawing.
pub(crate) fn stage_annotation(
    message_id: &str,
    field: Option<&str>,
    source: domain::annotation::Source,
    url: String,
    result: AnnotateResult,
    window: &mut Window,
    cx: &mut App,
) {
    let file: StagedFile = (result.name.clone(), "image/png".to_string(), result.png);
    let draft = card::draft_mut(message_id, cx);
    if let Some(at) = draft.annotations.iter().position(|a| a.source.attachment_id == source.attachment_id) {
        let key = draft.annotations[at].key;
        if draft.attachments.replace(key, file.clone()) {
            let staged = &mut draft.annotations[at];
            (staged.marks, staged.width, staged.height) = (result.marks, result.width, result.height);
            cx.refresh_windows();
            return;
        }
        // The entry left the strip meanwhile: stage it afresh.
        draft.annotations.remove(at);
    }
    let before = draft.attachments.last_key();
    stage(message_id, field, vec![file], window, cx);
    let draft = card::draft_mut(message_id, cx);
    let Some(key) = draft.attachments.last_key().filter(|key| Some(*key) != before) else {
        return;
    };
    draft.annotations.push(StagedAnnotation { key, source, url, width: result.width, height: result.height, marks: result.marks });
    cx.refresh_windows();
}

/// A press on a staged drawing: annotate mode again over its source.
fn reopen(message_id: &str, key: u64, window: &mut Window, cx: &mut App) {
    let Some(staged) = card::draft(message_id, cx).and_then(|draft| draft.annotations.iter().find(|a| a.key == key).cloned()) else {
        return;
    };
    let Some(target) = annotate_target(message_id, None, &staged.url, true, cx) else {
        return;
    };
    crate::annotator::open(target, None, window, cx);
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
