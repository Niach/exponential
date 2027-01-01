//! Messages and cards WITH files (EXP-2969; the spec is
//! `packages/domain-contract/fixtures/sealed-file.json`, its TS reference
//! `packages/domain-contract/src/sealed-file.ts`). The files' keys travel
//! inside the sealed content, beside the text or the card:
//!
//! ```text
//! body = "exp-sealed:v2:" epoch ":" base64url(seal(tree_public, JSON {rootId, sender, text, files}))
//! card = { ...clear, "sealed": "v2:" epoch ":" base64url(seal(tree_public, JSON {rootId, card, files, answerFiles?})) }
//! ```
//!
//! `seal` is [`push_seal`](crate::push_seal) with an HKDF info of its own
//! per kind of content, so none opens as another. What has no files stays
//! [`crate::sealed`]'s v1; [`open_message`] and [`open_file_card`] read both.

use std::collections::HashSet;

use serde_json::{Map, Value};
use thiserror::Error;

use crate::push::{open_info, random_bytes, seal_info_with};
use crate::sealed::{
    apply_card_stamps, b64url_decode, b64url_encode, embed_uploads, open_body, open_card, parse_sealed_value, split_card, OpenStatus,
    SealedValue, SEALED_BODY_PREFIX, SEALED_VERSION, SEAL_EPOCH_MAX,
};
use crate::sealed_file::{FileEntry, MAX_FILE_BYTES};

/// The version of a message or card with files.
pub const FILES_VERSION: &str = "v2";
pub const MESSAGE_INFO: &str = "exp/sealed-message/2";
pub const CARD_INFO: &str = "exp/sealed-card/2";
/// Files of one message (posters do not count).
pub const MAX_FILES: usize = 25;
/// Characters of a file's name.
pub const MAX_NAME_LENGTH: usize = 500;
/// The largest width, height or duration.
pub const MAX_MEASURE: u32 = i32::MAX as u32;
/// Objects and arrays inside each other in a card, itself included:
/// serde_json reads 127 levels, and the envelope around the card is one.
pub const MAX_CARD_DEPTH: usize = 126;
pub const SESSION_SENDER: &str = "session:";
/// The clear fields a reader lays over the opened card: what the server alone
/// decides. No other clear field reaches the reader but the `stamps`, a
/// closing `decision` and `fresh: false`.
pub const CARD_OVERLAY_FIELDS: [&str; 14] = [
    "messageId",
    "sessionId",
    "issueId",
    "pullRequestId",
    "event",
    "status",
    "final",
    "answered",
    "answeredBy",
    "dismissed",
    "withdrawn",
    "designSystem",
    "story",
    "result",
];
/// The decisions the server takes itself.
pub const CARD_CLOSINGS: [&str; 2] = ["dismissed", "superseded"];
/// The line of a message whose files cannot be opened, beside its text.
pub const FILES_REFUSED_TEXT: &str = "The files of this message can't be opened.";

/// One stored object: a file or its poster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedObject {
    /// A lower-case uuid.
    pub attachment_id: String,
    pub entry: FileEntry,
}

/// A file as its message or card lists it. Name and type are the sender's
/// claims: show them through [`clean_file_name`](crate::sealed_file::clean_file_name)
/// and [`file_display`](crate::sealed_file::file_display).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedFile {
    pub object: SealedObject,
    pub name: String,
    pub content_type: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u32>,
    pub poster: Option<SealedObject>,
}

/// Why a writer refused.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum SealError {
    /// None, too many, two that share an id or a key, or one that is not valid.
    #[error("the files are not valid")]
    Files,
    #[error("a picture is not among the files")]
    Picture,
    #[error("an answer's file is not among the files")]
    AnswerFile,
    /// Not a JSON object with a `kind`, or nested deeper than a reader reads
    /// ([`MAX_CARD_DEPTH`]).
    #[error("the card is not valid")]
    Card,
    #[error("the epoch is not valid")]
    Epoch,
    #[error("the tree's public key is not valid")]
    TreeKey,
}

impl SealError {
    pub fn as_str(self) -> &'static str {
        match self {
            SealError::Files => "files",
            SealError::Picture => "picture",
            SealError::AnswerFile => "answerFile",
            SealError::Card => "card",
            SealError::Epoch => "epoch",
            SealError::TreeKey => "treeKey",
        }
    }
}

// --- the list of files ---------------------------------------------------

/// A lower-case uuid.
pub fn is_attachment_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        })
}

/// A whole number from `min` to `max`, by VALUE: `640.0` and `1e3` are whole.
fn whole_number(value: &Value, min: u64, max: u64) -> Option<u64> {
    let number = value.as_f64()?;
    (number.fract() == 0.0 && number >= min as f64 && number <= max as f64).then_some(number as u64)
}

fn read_object(raw: &Value) -> Option<SealedObject> {
    let text = |field: &str| raw.get(field).and_then(Value::as_str);
    let of_length = |text: &str, bytes: usize| b64url_decode(text).is_some_and(|b| b.len() == bytes);
    Some(SealedObject {
        attachment_id: text("attachmentId").filter(|id| is_attachment_id(id))?.into(),
        entry: FileEntry {
            file_id: text("fileId").filter(|id| of_length(id, 16))?.into(),
            key: text("key").filter(|key| of_length(key, 32))?.into(),
            size: whole_number(raw.get("size")?, 0, MAX_FILE_BYTES)?,
        },
    })
}

/// The `files` of an opened envelope; `None` when ANY entry is wrong, there
/// are none or too many, or two objects share an attachment, an id or a key.
pub fn read_sealed_files(raw: &Value) -> Option<Vec<SealedFile>> {
    let raw = raw.as_array().filter(|files| (1..=MAX_FILES).contains(&files.len()))?;
    let mut out: Vec<SealedFile> = Vec::with_capacity(raw.len());
    for item in raw {
        let measure = |field: &str| item.get(field).and_then(|v| whole_number(v, 1, MAX_MEASURE as u64)).map(|n| n as u32);
        out.push(SealedFile {
            object: read_object(item)?,
            name: item.get("name")?.as_str().filter(|name| name.chars().count() <= MAX_NAME_LENGTH)?.into(),
            content_type: item.get("type")?.as_str()?.into(),
            width: measure("width"),
            height: measure("height"),
            duration_ms: measure("durationMs"),
            poster: match item.get("poster") {
                None | Some(Value::Null) => None,
                Some(poster) => Some(read_object(poster)?),
            },
        });
    }
    let objects = || out.iter().flat_map(|file| std::iter::once(&file.object).chain(&file.poster));
    let (mut attachments, mut ids, mut keys) = (HashSet::new(), HashSet::new(), HashSet::new());
    let distinct = objects().all(|o| attachments.insert(&o.attachment_id) && ids.insert(&o.entry.file_id) && keys.insert(&o.entry.key));
    distinct.then_some(out)
}

fn object_json(object: &SealedObject) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("attachmentId".into(), object.attachment_id.as_str().into());
    out.insert("fileId".into(), object.entry.file_id.as_str().into());
    out.insert("key".into(), object.entry.key.as_str().into());
    out.insert("size".into(), object.entry.size.into());
    out
}

/// The files as the envelope lists them ([`read_sealed_files`] reads it back).
/// It holds the keys: it belongs inside sealed content or a private store.
pub fn sealed_files_json(files: &[SealedFile]) -> Value {
    let one = |file: &SealedFile| {
        let mut out = object_json(&file.object);
        out.insert("name".into(), file.name.as_str().into());
        out.insert("type".into(), file.content_type.as_str().into());
        for (field, value) in [("width", file.width), ("height", file.height), ("durationMs", file.duration_ms)] {
            if let Some(value) = value {
                out.insert(field.into(), value.into());
            }
        }
        if let Some(poster) = &file.poster {
            out.insert("poster".into(), Value::Object(object_json(poster)));
        }
        Value::Object(out)
    };
    Value::Array(files.iter().map(one).collect())
}

/// JSON a host wrote (a card, a list of files) as a value. An escaped half of
/// a surrogate pair (`\ud83d` alone, which some hosts write) becomes U+FFFD:
/// a reader refuses it. `None` = not JSON.
pub fn parse_host_json(json: &str) -> Option<Value> {
    serde_json::from_str(&whole_escapes(json)).ok()
}

fn whole_escapes(json: &str) -> String {
    let bytes = json.as_bytes();
    let unit = |at: usize| -> Option<u16> {
        let digits = bytes.get(at..at + 6)?.strip_prefix(b"\\u")?;
        if !digits.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        u16::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
    };
    let mut out = String::with_capacity(json.len());
    let (mut at, mut copied) = (0, 0);
    while at < bytes.len() {
        if bytes[at] != b'\\' {
            at += 1;
            continue;
        }
        match unit(at) {
            Some(0xd800..=0xdbff) if matches!(unit(at + 6), Some(0xdc00..=0xdfff)) => at += 12,
            Some(0xd800..=0xdfff) => {
                out.push_str(&json[copied..at]);
                out.push_str("\\ufffd");
                at += 6;
                copied = at;
            }
            // The escape and what it escapes: `\\ud83d` is text.
            _ => at += 2,
        }
    }
    out.push_str(&json[copied..]);
    out
}

// --- the envelope --------------------------------------------------------

fn seal_v2(eph: [u8; 32], tree_public: &[u8; 32], epoch: u32, info: &str, mut content: Map<String, Value>, files: &[SealedFile]) -> Result<String, SealError> {
    if epoch == 0 || epoch > SEAL_EPOCH_MAX {
        return Err(SealError::Epoch);
    }
    // What was read, not what was given: a reader takes exactly this.
    let files = read_sealed_files(&sealed_files_json(files)).ok_or(SealError::Files)?;
    content.insert("files".into(), sealed_files_json(&files));
    let plaintext = Value::Object(content).to_string();
    // Read back the way a reader does ([`open_v2`]): what it cannot read is
    // not sealed. Only a card can fail here, by its depth.
    serde_json::from_str::<Value>(&plaintext).map_err(|_| SealError::Card)?;
    let sealed = seal_info_with(eph, tree_public, plaintext.as_bytes(), info.as_bytes()).map_err(|_| SealError::TreeKey)?;
    Ok(format!("{FILES_VERSION}:{epoch}:{}", b64url_encode(&sealed)))
}

/// The value after its version when it is a v2 one (`v2` or `v2:…`).
fn after_v2(value: &str) -> Option<&str> {
    value.strip_prefix(FILES_VERSION).filter(|rest| rest.is_empty() || rest.starts_with(':'))
}

/// Whether a row's body or card is of the version that carries files. What
/// it holds shows only once it is opened.
pub fn carries_files(body: Option<&str>, card: Option<&Value>) -> bool {
    let body = body.and_then(|body| body.strip_prefix(SEALED_BODY_PREFIX));
    let card = card.and_then(|card| card.get("sealed")).and_then(Value::as_str);
    [body, card].into_iter().flatten().any(|value| after_v2(value).is_some())
}

/// The JSON object inside a v2 value (`rest` = what follows the version).
///
/// serde_json reads no number beyond a double (`1e999`) and nothing nested
/// deeper than 127 levels: such content is `Refused` as a whole. The
/// TypeScript reference reads both (it leaves such a width out). The two
/// agree on everything the writers here produce, so every app reads through
/// this function.
fn open_v2(
    rest: &str,
    keys: &dyn Fn(u32) -> Option<[u8; 32]>,
    info: &str,
) -> Result<(u32, Map<String, Value>), (MessageStatus, Option<u32>)> {
    // The grammar after the version is v1's.
    let (epoch, sealed) = match parse_sealed_value(&format!("{SEALED_VERSION}{rest}")) {
        SealedValue::Sealed { epoch, sealed } => (epoch, sealed),
        SealedValue::Unsupported { .. } => return Err((MessageStatus::Unsupported, None)),
        SealedValue::Malformed => return Err((MessageStatus::Malformed, None)),
    };
    let secret = keys(epoch).ok_or((MessageStatus::NoKey, Some(epoch)))?;
    let content = open_info(&secret, &sealed, info.as_bytes()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
    match content {
        Some(Value::Object(content)) => Ok((epoch, content)),
        _ => Err((MessageStatus::Refused, Some(epoch))),
    }
}

/// [`OpenStatus`] and `wrongMessage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageStatus {
    /// Not sealed.
    Plain,
    Opened,
    /// No secret for its epoch (yet).
    NoKey,
    /// A newer envelope version.
    Unsupported,
    /// Not an envelope.
    Malformed,
    /// The secret did not authenticate it (or the content is invalid).
    Refused,
    /// Sealed for another tree, or by another sender than the row says.
    WrongMessage,
}

impl MessageStatus {
    /// The fixture / TS spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            MessageStatus::Plain => "plain",
            MessageStatus::Opened => "opened",
            MessageStatus::NoKey => "noKey",
            MessageStatus::Unsupported => "unsupported",
            MessageStatus::Malformed => "malformed",
            MessageStatus::Refused => "refused",
            MessageStatus::WrongMessage => "wrongMessage",
        }
    }
    fn readable(self) -> bool {
        matches!(self, MessageStatus::Plain | MessageStatus::Opened)
    }
}

impl From<OpenStatus> for MessageStatus {
    fn from(status: OpenStatus) -> Self {
        match status {
            OpenStatus::Plain => MessageStatus::Plain,
            OpenStatus::Opened => MessageStatus::Opened,
            OpenStatus::NoKey => MessageStatus::NoKey,
            OpenStatus::Unsupported => MessageStatus::Unsupported,
            OpenStatus::Malformed => MessageStatus::Malformed,
            OpenStatus::Refused => MessageStatus::Refused,
        }
    }
}

// --- messages ------------------------------------------------------------

/// The `sender` of a session's (an agent's) message; a person's is their
/// `messages.author_id`.
pub fn session_sender(session_id: &str) -> String {
    format!("{SESSION_SENDER}{session_id}")
}

/// `messages.body` of a message WITH files; one without keeps
/// [`seal_body`](crate::sealed::seal_body). `text` is empty when the message
/// is only files.
pub fn seal_message(tree_public: &[u8; 32], epoch: u32, root_id: &str, sender: &str, text: &str, files: &[SealedFile]) -> Result<String, SealError> {
    let mut content = Map::new();
    content.insert("rootId".into(), root_id.into());
    content.insert("sender".into(), sender.into());
    content.insert("text".into(), text.into());
    Ok(format!("{SEALED_BODY_PREFIX}{}", seal_v2(random_bytes(), tree_public, epoch, MESSAGE_INFO, content, files)?))
}

/// What a row's content was sealed for, as this install synced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedRow {
    pub root_id: String,
    pub author_kind: String,
    pub author_id: Option<String>,
    pub author_session_id: Option<String>,
}

/// Whether the row says who wrote it. A deleted account or session leaves no
/// id to compare; whether a person or a session wrote it is always compared.
fn sent_by(sender: &str, row: &SealedRow) -> bool {
    let session = sender.strip_prefix(SESSION_SENDER);
    match (row.author_kind.as_str(), session) {
        ("agent", Some(id)) => row.author_session_id.as_deref().is_none_or(|author| author == id),
        ("user", None) => row.author_id.as_deref().is_none_or(|author| author == sender),
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedMessage {
    pub status: MessageStatus,
    pub epoch: Option<u32>,
    /// Set for `Plain` and `Opened` only.
    pub text: Option<String>,
    /// With a text: `None` = the message HAS files and they cannot be opened
    /// ([`FILES_REFUSED_TEXT`] stands beside the text); empty = it has none.
    pub files: Option<Vec<SealedFile>>,
}

/// Opens any body: plaintext, v1 (text only) and v2 (text and files).
pub fn open_message(body: &str, row: &SealedRow, keys: &dyn Fn(u32) -> Option<[u8; 32]>) -> OpenedMessage {
    let Some(rest) = body.strip_prefix(SEALED_BODY_PREFIX).and_then(after_v2) else {
        let opened = open_body(body, keys);
        let files = opened.text.is_some().then(Vec::new);
        return OpenedMessage { status: opened.status.into(), epoch: opened.epoch, text: opened.text, files };
    };
    let closed = |status, epoch| OpenedMessage { status, epoch, text: None, files: None };
    let (epoch, content) = match open_v2(rest, keys, MESSAGE_INFO) {
        Ok(opened) => opened,
        Err((status, epoch)) => return closed(status, epoch),
    };
    let field = |name: &str| content.get(name).and_then(Value::as_str);
    let (Some(root_id), Some(sender), Some(text)) = (field("rootId"), field("sender"), field("text")) else {
        return closed(MessageStatus::Refused, Some(epoch));
    };
    if root_id != row.root_id || !sent_by(sender, row) {
        return closed(MessageStatus::WrongMessage, Some(epoch));
    }
    OpenedMessage {
        status: MessageStatus::Opened,
        epoch: Some(epoch),
        text: Some(text.into()),
        files: content.get("files").and_then(read_sealed_files),
    }
}

// --- cards ---------------------------------------------------------------

/// The clear part of a card with files: [`split_card`]'s, with `pictures`
/// only on a result, whose labels a pull request's picture check reads.
pub fn clear_file_card(card: &Value) -> Result<Map<String, Value>, SealError> {
    let (mut clear, _) = split_card(card).map_err(|_| SealError::Card)?;
    let set = |field: &str| card.get(field).filter(|v| !v.is_null());
    let result = set("result").or_else(|| set("story")) != Some(&Value::Bool(false));
    if !(result && card.get("kind").and_then(Value::as_str) == Some("surface")) {
        clear.remove("pictures");
    }
    Ok(clear)
}

fn picture_id(picture: &Value) -> Option<&str> {
    picture.get("attachmentId").and_then(Value::as_str)
}

/// `messages.card` of a card or an answer WITH files; one without keeps
/// [`seal_card`](crate::sealed::seal_card). `answer_files` = the attachment
/// ids of the files that came with the ANSWER. Whoever answers passes the
/// card's own files again.
pub fn seal_file_card(
    tree_public: &[u8; 32],
    epoch: u32,
    root_id: &str,
    card: &Value,
    files: &[SealedFile],
    answer_files: &[String],
) -> Result<Value, SealError> {
    let mut clear = clear_file_card(card)?;
    let ids: HashSet<&str> = files.iter().map(|file| file.object.attachment_id.as_str()).collect();
    let pictures = card.get("pictures").and_then(Value::as_array);
    if pictures.into_iter().flatten().any(|picture| !picture_id(picture).is_some_and(|id| ids.contains(id))) {
        return Err(SealError::Picture);
    }
    if answer_files.iter().any(|id| !ids.contains(id.as_str())) {
        return Err(SealError::AnswerFile);
    }
    let mut full = card.as_object().cloned().ok_or(SealError::Card)?;
    full.remove("sealed");
    let mut content = Map::new();
    content.insert("rootId".into(), root_id.into());
    content.insert("card".into(), Value::Object(full));
    if !answer_files.is_empty() {
        content.insert("answerFiles".into(), answer_files.into());
    }
    clear.insert("sealed".into(), seal_v2(random_bytes(), tree_public, epoch, CARD_INFO, content, files)?.into());
    Ok(Value::Object(clear))
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenedFileCard {
    pub status: MessageStatus,
    pub epoch: Option<u32>,
    /// Plain / opened: the full card. Otherwise the clear part alone.
    pub card: Value,
    /// As in [`OpenedMessage::files`].
    pub files: Option<Vec<SealedFile>>,
    /// The attachment ids of `files` that came with the answer; the others
    /// belong to the card itself.
    pub answer_files: Vec<String>,
}

/// As [`open_card`], for v1 and v2. `root_id` = the row's tree.
pub fn open_file_card(card: &Value, root_id: &str, keys: &dyn Fn(u32) -> Option<[u8; 32]>) -> OpenedFileCard {
    let Some(rest) = card.get("sealed").and_then(Value::as_str).and_then(after_v2) else {
        let opened = open_card(card, keys);
        let status = MessageStatus::from(opened.status);
        let files = status.readable().then(Vec::new);
        return OpenedFileCard { status, epoch: opened.epoch, card: opened.card, files, answer_files: Vec::new() };
    };
    let mut clear = card.as_object().cloned().unwrap_or_default();
    clear.remove("sealed");
    let closed = |status, epoch, clear| OpenedFileCard { status, epoch, card: Value::Object(clear), files: None, answer_files: Vec::new() };
    let (epoch, mut content) = match open_v2(rest, keys, CARD_INFO) {
        Ok(opened) => opened,
        Err((status, epoch)) => return closed(status, epoch, clear),
    };
    let (Some(Value::String(sealed_for)), Some(Value::Object(inner))) = (content.remove("rootId"), content.remove("card")) else {
        return closed(MessageStatus::Refused, Some(epoch), clear);
    };
    if inner.get("kind") != clear.get("kind") {
        return closed(MessageStatus::Refused, Some(epoch), clear);
    }
    if sealed_for != root_id {
        return closed(MessageStatus::WrongMessage, Some(epoch), clear);
    }
    let files = content.get("files").and_then(read_sealed_files);
    let answer_files = read_answer_files(content.get("answerFiles"), files.as_deref().unwrap_or_default());
    let card = Value::Object(overlay_file_card(inner, &clear, files.as_deref().unwrap_or_default()));
    OpenedFileCard { status: MessageStatus::Opened, epoch: Some(epoch), card, files, answer_files }
}

/// The opened card with what the server alone decides laid over it. Its
/// pictures are those among the files, and its texts embed those alone.
fn overlay_file_card(mut card: Map<String, Value>, clear: &Map<String, Value>, files: &[SealedFile]) -> Map<String, Value> {
    for field in CARD_OVERLAY_FIELDS {
        if let Some(value) = clear.get(field) {
            card.insert(field.into(), value.clone());
        }
    }
    // The server closes a card; only the sealed card says it was approved.
    if let Some(decision) = clear.get("decision").filter(|d| d.as_str().is_some_and(|d| CARD_CLOSINGS.contains(&d))) {
        card.insert("decision".into(), decision.clone());
    }
    // Nor that it starts fresh: the server only says that it could not.
    if clear.get("fresh") == Some(&Value::Bool(false)) {
        card.insert("fresh".into(), Value::Bool(false));
    }
    apply_card_stamps(&mut card, clear.get("stamps"));
    let Some(pictures) = card.get_mut("pictures").and_then(Value::as_array_mut) else { return card };
    pictures.retain(|picture| picture_id(picture).is_some_and(|id| files.iter().any(|file| file.object.attachment_id == id)));
    let label = |picture: &Value| Some((picture.get("label")?.as_str()?.to_string(), picture_id(picture)?.to_string()));
    let labels: Vec<(String, String)> = pictures.iter().filter_map(label).collect();
    // Of two with one label the first: no embed of it is left for the second.
    embed_uploads(&mut card, &labels);
    card
}

fn read_answer_files(raw: Option<&Value>, files: &[SealedFile]) -> Vec<String> {
    let named: HashSet<&str> = raw.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    files.iter().map(|file| &file.object.attachment_id).filter(|id| named.contains(id.as_str())).cloned().collect()
}

// --- what a message shows, what a sender keeps ---------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownFile {
    pub file: SealedFile,
    /// The row no longer names its attachment: no longer available.
    pub gone: bool,
}

/// What a message shows for each of its files (`attachment_ids` = the row's).
/// An attachment only the row names is not shown.
pub fn shown_files(files: &[SealedFile], attachment_ids: Option<&[String]>) -> Vec<ShownFile> {
    let stored = attachment_ids.unwrap_or_default();
    files.iter().map(|file| ShownFile { file: file.clone(), gone: !stored.contains(&file.object.attachment_id) }).collect()
}

/// The sender may drop its keys and originals: the message or card it got
/// BACK opens (`status`, `files`) and holds exactly the files it sealed, each
/// still named by the row.
pub fn sender_may_forget(sent: &[SealedFile], status: MessageStatus, files: Option<&[SealedFile]>, attachment_ids: Option<&[String]>) -> bool {
    let (MessageStatus::Opened, Some(files)) = (status, files) else { return false };
    let stored = attachment_ids.unwrap_or_default();
    files.len() == sent.len()
        && files
            .iter()
            .zip(sent)
            .all(|(file, sent)| file.object == sent.object && file.poster == sent.poster && stored.contains(&file.object.attachment_id))
}

#[cfg(test)]
#[path = "sealed_message_tests.rs"]
mod tests;
