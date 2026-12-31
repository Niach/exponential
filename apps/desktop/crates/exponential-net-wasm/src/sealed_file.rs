//! Sealed chat files and the messages and cards that carry their keys
//! (EXP-2969, `enet_core::sealed_file` + `enet_core::sealed_message`;
//! packages/domain-contract/fixtures/sealed-file.json is the spec, the web
//! app's own reference is @exp/domain-contract/sealed-file). Nothing in the
//! app calls these yet.
//!
//! ```js
//! const sealer = new FileSealer();
//! for await (const chunk of file.stream()) sealer.update(chunk);
//! const { parts, fileId, key, size } = sealer.finish();   // new Blob(parts)
//!
//! const opener = new FileOpener(fileId, key, size, storedBytes);
//! for await (const chunk of response.body) opener.update(chunk);
//! const parts = opener.finish();                           // Uint8Array[]
//! ```
//!
//! A file goes through in blocks: the wasm memory holds a few, the finished
//! parts live in the page's own memory once. An opener gives nothing until
//! `finish()`, when the whole file verified. Files cross as the JSON the
//! envelope lists (`filesJson`: it holds the keys), cards as JSON.
//!
//! What is refused throws an `Error` with a `code`: a file's `malformed`,
//! `unsupported`, `wrongFile`, `length`, `refused`, `tooLarge`; a writer's
//! `files`, `picture`, `answerFile`, `card`, `epoch`, `treeKey`; `finished`
//! for a sealer or opener used again. No message shows a key.

use enet_core::sealed_file as file;
use enet_core::sealed_message as message;
use js_sys::{Array, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;

use crate::{epoch_keys, epoch_value, err, obj};

fn coded(code: &str, reason: &str) -> JsValue {
    let error = js_sys::Error::new(reason);
    let _ = Reflect::set(&error, &"code".into(), &code.into());
    error.into()
}

fn file_error(e: file::FileError) -> JsValue {
    coded(e.as_str(), &e.to_string())
}

fn seal_error(e: message::SealError) -> JsValue {
    coded(e.as_str(), &e.to_string())
}

fn finished() -> JsValue {
    coded("finished", "already finished")
}

/// A JS number as a size; what is none matches no file.
fn whole(size: f64) -> u64 {
    if size >= 0.0 && size.fract() == 0.0 {
        size as u64
    } else {
        u64::MAX
    }
}

/// `chunk` block by block through `each`, what comes out as parts.
fn in_blocks(chunk: &Uint8Array, parts: &Array, mut each: impl FnMut(&[u8], &mut Vec<u8>) -> Result<(), file::FileError>) -> Result<(), JsValue> {
    let mut block = vec![0u8; file::FILE_BLOCK_BYTES.min(chunk.length() as usize)];
    let mut out = Vec::new();
    let mut at = 0;
    while at < chunk.length() {
        let next = chunk.subarray(at, chunk.length().min(at + file::FILE_BLOCK_BYTES as u32));
        let block = &mut block[..next.length() as usize];
        next.copy_to(block);
        each(block, &mut out).map_err(file_error)?;
        push_part(parts, &mut out);
        at += next.length();
    }
    Ok(())
}

fn push_part(parts: &Array, out: &mut Vec<u8>) {
    if !out.is_empty() {
        parts.push(&Uint8Array::from(&out[..]));
        out.clear();
    }
}

/// Seals ONE file under a new key and id.
#[wasm_bindgen]
pub struct FileSealer {
    sealer: Option<file::FileSealer>,
    parts: Array,
}

#[wasm_bindgen]
impl FileSealer {
    #[wasm_bindgen(constructor)]
    #[allow(clippy::new_without_default)]
    pub fn new() -> FileSealer {
        FileSealer { sealer: Some(file::FileSealer::new()), parts: Array::new() }
    }

    /// The next bytes of the file, in chunks of any size.
    pub fn update(&mut self, chunk: &Uint8Array) -> Result<(), JsValue> {
        let sealer = self.sealer.as_mut().ok_or_else(finished)?;
        in_blocks(chunk, &self.parts, |block, out| sealer.update(block, out))
    }

    /// `{parts: Uint8Array[], fileId, key, size}`: the stored bytes and what
    /// opens them.
    pub fn finish(&mut self) -> Result<JsValue, JsValue> {
        let sealer = self.sealer.take().ok_or_else(finished)?;
        let parts = std::mem::take(&mut self.parts);
        let mut out = Vec::new();
        let entry = sealer.finish(&mut out).map_err(file_error)?;
        push_part(&parts, &mut out);
        Ok(obj(&[
            ("parts", parts.into()),
            ("fileId", entry.file_id.into()),
            ("key", entry.key.into()),
            ("size", JsValue::from_f64(entry.size as f64)),
        ]))
    }
}

/// Opens ONE stored file; `storedBytes` = the stored object's length. It
/// keeps the blocks it opened to itself until `finish()`. An app that abandons
/// a download halfway calls `free()`, which drops them; an app that writes
/// the finished parts to a file does so in its own private storage, and
/// deletes that at sign-out.
#[wasm_bindgen]
pub struct FileOpener {
    opener: Option<file::FileOpener>,
    parts: Array,
}

#[wasm_bindgen]
impl FileOpener {
    #[wasm_bindgen(constructor)]
    pub fn new(file_id: String, key: String, size: f64, stored_bytes: f64) -> Result<FileOpener, JsValue> {
        let entry = file::FileEntry { file_id, key, size: whole(size) };
        let opener = file::FileOpener::new(&entry, whole(stored_bytes)).map_err(file_error)?;
        Ok(FileOpener { opener: Some(opener), parts: Array::new() })
    }

    /// The next stored bytes, in chunks of any size. After a refusal nothing
    /// of the file is kept.
    pub fn update(&mut self, chunk: &Uint8Array) -> Result<(), JsValue> {
        let opener = self.opener.as_mut().ok_or_else(finished)?;
        let done = in_blocks(chunk, &self.parts, |block, out| opener.update(block, out));
        if done.is_err() {
            self.parts = Array::new();
        }
        done
    }

    /// `Uint8Array[]`: the whole file, after its last block verified.
    pub fn finish(&mut self) -> Result<Array, JsValue> {
        let opener = self.opener.take().ok_or_else(finished)?;
        let parts = std::mem::take(&mut self.parts);
        opener.finish().map_err(file_error)?;
        Ok(parts)
    }
}

/// The exact length of a file of `size` bytes once sealed.
#[wasm_bindgen(js_name = sealedFileBytes)]
pub fn sealed_file_bytes(size: f64) -> f64 {
    file::sealed_file_bytes(whole(size)) as f64
}

/// `{display, type}`: `picture`, `video`, `audio` in place under that type,
/// else `download` as `application/octet-stream`.
#[wasm_bindgen(js_name = fileDisplay)]
pub fn file_display(content_type: String) -> JsValue {
    let (display, content_type) = file::file_display(&content_type);
    obj(&[("display", display.as_str().into()), ("type", content_type.into())])
}

/// A sender's file name as it is shown and as a device writes it.
#[wasm_bindgen(js_name = cleanFileName)]
pub fn clean_file_name(name: String) -> String {
    file::clean_file_name(&name)
}

// --- messages and cards with files ---------------------------------------

fn tree_public(public_key: &str) -> Result<[u8; 32], JsValue> {
    enet_core::sealed::public_key_from_b64(public_key).map_err(|_| seal_error(message::SealError::TreeKey))
}

fn read_files(json: &str) -> Result<Vec<message::SealedFile>, JsValue> {
    message::parse_host_json(json)
        .and_then(|files| message::read_sealed_files(&files))
        .ok_or_else(|| seal_error(message::SealError::Files))
}

fn read_card(json: &str) -> Result<serde_json::Value, JsValue> {
    message::parse_host_json(json).ok_or_else(|| seal_error(message::SealError::Card))
}

fn files_value(files: Option<&[message::SealedFile]>) -> JsValue {
    files.map_or(JsValue::NULL, |files| message::sealed_files_json(files).to_string().into())
}

/// The `sender` of a session's message; a person's is their `author_id`.
#[wasm_bindgen(js_name = sessionSender)]
pub fn session_sender(session_id: String) -> String {
    message::session_sender(&session_id)
}

/// `messages.body` of a message WITH files: `exp-sealed:v2:<epoch>:<b64url>`.
/// One without files keeps `sealBody`.
#[wasm_bindgen(js_name = sealMessage)]
pub fn seal_message(tree_public_key: String, epoch: u32, root_id: String, sender: String, text: String, files_json: String) -> Result<String, JsValue> {
    let files = read_files(&files_json)?;
    message::seal_message(&tree_public(&tree_public_key)?, epoch, &root_id, &sender, &text, &files).map_err(seal_error)
}

/// `{status, epoch, text, filesJson}`. `row` = `{rootId, authorKind, authorId,
/// authorSessionId}` as synced. With a text, `filesJson` null = the message
/// HAS files and they cannot be opened, `[]` = it has none.
#[wasm_bindgen(js_name = openMessage)]
pub fn open_message(body: String, row: JsValue, keys: Array) -> Result<JsValue, JsValue> {
    let field = |name: &str| Reflect::get(&row, &name.into()).map(|v| v.as_string());
    let row = message::SealedRow {
        root_id: field("rootId")?.ok_or_else(|| err("row.rootId must be a string"))?,
        author_kind: field("authorKind")?.ok_or_else(|| err("row.authorKind must be a string"))?,
        author_id: field("authorId")?,
        author_session_id: field("authorSessionId")?,
    };
    let opened = message::open_message(&body, &row, &epoch_keys(keys)?);
    Ok(obj(&[
        ("status", opened.status.as_str().into()),
        ("epoch", epoch_value(opened.epoch)),
        ("text", opened.text.map_or(JsValue::NULL, Into::into)),
        ("filesJson", files_value(opened.files.as_deref())),
    ]))
}

/// `messages.card` of a card or an answer WITH files, as JSON. One without
/// files keeps `sealCard`. Whoever answers passes the card's own files again.
#[wasm_bindgen(js_name = sealFileCard)]
pub fn seal_file_card(
    tree_public_key: String,
    epoch: u32,
    root_id: String,
    card_json: String,
    files_json: String,
    answer_files: Vec<String>,
) -> Result<String, JsValue> {
    let (card, files) = (read_card(&card_json)?, read_files(&files_json)?);
    let sealed = message::seal_file_card(&tree_public(&tree_public_key)?, epoch, &root_id, &card, &files, &answer_files);
    Ok(sealed.map_err(seal_error)?.to_string())
}

/// The clear part of a card with files, as JSON.
#[wasm_bindgen(js_name = clearFileCard)]
pub fn clear_file_card(card_json: String) -> Result<String, JsValue> {
    Ok(serde_json::Value::Object(message::clear_file_card(&read_card(&card_json)?).map_err(seal_error)?).to_string())
}

/// `{status, epoch, cardJson, filesJson, answerFiles}`, for v1 and v2 cards;
/// `rootId` = the row's tree.
#[wasm_bindgen(js_name = openFileCard)]
pub fn open_file_card(card_json: String, root_id: String, keys: Array) -> Result<JsValue, JsValue> {
    let card: serde_json::Value = serde_json::from_str(&card_json).map_err(|_| err("the card is not JSON"))?;
    let opened = message::open_file_card(&card, &root_id, &epoch_keys(keys)?);
    Ok(obj(&[
        ("status", opened.status.as_str().into()),
        ("epoch", epoch_value(opened.epoch)),
        ("cardJson", opened.card.to_string().into()),
        ("filesJson", files_value(opened.files.as_deref())),
        ("answerFiles", opened.answer_files.into_iter().map(JsValue::from).collect::<Array>().into()),
    ]))
}

/// `[{attachmentId, gone}]`: what a message shows for each of its files
/// (`attachmentIds` = the row's).
#[wasm_bindgen(js_name = shownFiles)]
pub fn shown_files(files_json: String, attachment_ids: Option<Vec<String>>) -> Result<Array, JsValue> {
    let shown = message::shown_files(&read_files(&files_json)?, attachment_ids.as_deref());
    Ok(shown
        .into_iter()
        .map(|shown| obj(&[("attachmentId", shown.file.object.attachment_id.into()), ("gone", shown.gone.into())]))
        .collect())
}

/// Whether the sender may drop its keys and originals: `status` and
/// `filesJson` are what the message or card it got BACK opened to.
#[wasm_bindgen(js_name = senderMayForget)]
pub fn sender_may_forget(
    sent_json: String,
    status: String,
    files_json: Option<String>,
    attachment_ids: Option<Vec<String>>,
) -> Result<bool, JsValue> {
    let Some(files) = files_json.filter(|_| status == message::MessageStatus::Opened.as_str()) else { return Ok(false) };
    // An empty list (a message without files) is not the sent one.
    let Ok(files) = read_files(&files) else { return Ok(false) };
    Ok(message::sender_may_forget(&read_files(&sent_json)?, message::MessageStatus::Opened, Some(&files), attachment_ids.as_deref()))
}
