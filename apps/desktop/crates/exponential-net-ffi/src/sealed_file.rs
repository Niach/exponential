//! Sealed chat files and the messages and cards that carry their keys
//! (EXP-2969, `enet_core::sealed_file` + `enet_core::sealed_message`;
//! packages/domain-contract/fixtures/sealed-file.json is the spec). In the
//! push-only build too. No app calls these yet.
//!
//! Files go from path to path, a few blocks in memory. Every call here
//! blocks: make it off the main thread. No error and no printed record shows
//! a key.

use std::path::Path;

use enet_core::sealed_file as file;
use enet_core::sealed_message as message;

use crate::{epoch_keys, EnetEpochKey, EnetError};

/// Why a file was not sealed or opened.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum EnetFileError {
    /// Not a sealed file, or a key or file id of the wrong length.
    Malformed,
    /// A newer format.
    Unsupported,
    /// The stored bytes are another file's.
    WrongFile,
    /// Not the length the listed size gives.
    Length,
    /// A block did not authenticate.
    Refused,
    /// Sealing only: above 50 MB.
    TooLarge,
    /// Reading or writing a file failed (the system's own words).
    Io { reason: String },
}

impl std::error::Error for EnetFileError {}

impl std::fmt::Display for EnetFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use file::FileError as E;
        let same = match self {
            Self::Malformed => E::Malformed,
            Self::Unsupported => E::Unsupported,
            Self::WrongFile => E::WrongFile,
            Self::Length => E::Length,
            Self::Refused => E::Refused,
            Self::TooLarge => E::TooLarge,
            Self::Io { reason } => E::Io(reason.clone()),
        };
        same.fmt(f)
    }
}

impl From<file::FileError> for EnetFileError {
    fn from(e: file::FileError) -> Self {
        use file::FileError as E;
        match e {
            E::Malformed => Self::Malformed,
            E::Unsupported => Self::Unsupported,
            E::WrongFile => Self::WrongFile,
            E::Length => Self::Length,
            E::Refused => Self::Refused,
            E::TooLarge => Self::TooLarge,
            E::Io(reason) => Self::Io { reason },
        }
    }
}

/// Why a message or card with files was not sealed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Error)]
pub enum EnetSealError {
    /// None, too many, two that share an id or a key, or one that is not valid.
    Files,
    /// A picture of the card is not among the files.
    Picture,
    /// An answer's file is not among the files.
    AnswerFile,
    /// Not a JSON object with a `kind`, or nested deeper than 126 levels.
    Card,
    Epoch,
    /// The tree's public key.
    TreeKey,
}

impl std::error::Error for EnetSealError {}

impl std::fmt::Display for EnetSealError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use message::SealError as E;
        let same = match self {
            Self::Files => E::Files,
            Self::Picture => E::Picture,
            Self::AnswerFile => E::AnswerFile,
            Self::Card => E::Card,
            Self::Epoch => E::Epoch,
            Self::TreeKey => E::TreeKey,
        };
        same.fmt(f)
    }
}

impl From<message::SealError> for EnetSealError {
    fn from(e: message::SealError) -> Self {
        use message::SealError as E;
        match e {
            E::Files => Self::Files,
            E::Picture => Self::Picture,
            E::AnswerFile => Self::AnswerFile,
            E::Card => Self::Card,
            E::Epoch => Self::Epoch,
            E::TreeKey => Self::TreeKey,
        }
    }
}

/// What opens one sealed file. Printed without its key.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
#[uniffi::export(Debug, Display)]
pub struct EnetFileEntry {
    pub file_id: String,
    pub key: String,
    /// The readable file's bytes.
    pub size: u64,
}

impl std::fmt::Debug for EnetFileEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        file::FileEntry::from(self.clone()).fmt(f)
    }
}

impl std::fmt::Display for EnetFileEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, f)
    }
}

impl From<file::FileEntry> for EnetFileEntry {
    fn from(e: file::FileEntry) -> Self {
        Self { file_id: e.file_id, key: e.key, size: e.size }
    }
}

impl From<EnetFileEntry> for file::FileEntry {
    fn from(e: EnetFileEntry) -> Self {
        Self { file_id: e.file_id, key: e.key, size: e.size }
    }
}

/// One stored object: a file or its poster.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EnetSealedObject {
    /// A lower-case uuid.
    pub attachment_id: String,
    pub entry: EnetFileEntry,
}

/// A file as its message or card lists it. Name and type are the sender's
/// claims: show them through `cleanFileName` and `fileDisplay`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EnetSealedFile {
    pub object: EnetSealedObject,
    pub name: String,
    pub content_type: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u32>,
    pub poster: Option<EnetSealedObject>,
}

impl From<message::SealedObject> for EnetSealedObject {
    fn from(o: message::SealedObject) -> Self {
        Self { attachment_id: o.attachment_id, entry: o.entry.into() }
    }
}

impl From<EnetSealedObject> for message::SealedObject {
    fn from(o: EnetSealedObject) -> Self {
        Self { attachment_id: o.attachment_id, entry: o.entry.into() }
    }
}

impl From<message::SealedFile> for EnetSealedFile {
    fn from(f: message::SealedFile) -> Self {
        Self {
            object: f.object.into(),
            name: f.name,
            content_type: f.content_type,
            width: f.width,
            height: f.height,
            duration_ms: f.duration_ms,
            poster: f.poster.map(Into::into),
        }
    }
}

impl From<EnetSealedFile> for message::SealedFile {
    fn from(f: EnetSealedFile) -> Self {
        Self {
            object: f.object.into(),
            name: f.name,
            content_type: f.content_type,
            width: f.width,
            height: f.height,
            duration_ms: f.duration_ms,
            poster: f.poster.map(Into::into),
        }
    }
}

fn core_files(files: Vec<EnetSealedFile>) -> Vec<message::SealedFile> {
    files.into_iter().map(Into::into).collect()
}

fn tree_public(public_key: &str) -> Result<[u8; 32], EnetSealError> {
    enet_core::sealed::public_key_from_b64(public_key).map_err(|_| EnetSealError::TreeKey)
}

// --- files ---------------------------------------------------------------

/// Seals the file at `source` into `target` under a new key and id. `target`
/// appears (or is replaced) only when all of it is written. A retry uploads
/// that very file again or seals again.
#[uniffi::export]
pub fn seal_file(source: String, target: String) -> Result<EnetFileEntry, EnetFileError> {
    Ok(file::seal_file(Path::new(&source), Path::new(&target))?.into())
}

/// Opens the stored file at `source` into `target` (readable by this app's
/// user alone). `target` appears (or is replaced) only after the whole file
/// verified; on an error nothing is left.
///
/// `target` lies in a private folder of the app, never directly in Downloads
/// or another shared folder; saving a file elsewhere is a copy of the opened
/// one. While it is written, its blocks are in `.<random>.exp-part` beside
/// `target`. Only a killed app leaves such a file behind: delete them at the
/// app's start and on sign-out or account removal, never while a file is
/// being opened or sealed.
#[uniffi::export]
pub fn open_sealed_file(entry: EnetFileEntry, source: String, target: String) -> Result<(), EnetFileError> {
    Ok(file::open_file(&entry.into(), Path::new(&source), Path::new(&target))?)
}

/// The exact length of a file of `size` bytes once sealed.
#[uniffi::export]
pub fn sealed_file_bytes(size: u64) -> u64 {
    file::sealed_file_bytes(size)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EnetFileDisplay {
    Picture,
    Video,
    Audio,
    Download,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EnetShownType {
    pub display: EnetFileDisplay,
    /// The type it is shown or saved under, never the sender's own words.
    pub content_type: String,
}

/// How a file of the listed type is shown: in place only on an exact match.
#[uniffi::export]
pub fn file_display(content_type: String) -> EnetShownType {
    let (display, content_type) = file::file_display(&content_type);
    let display = match display {
        file::FileDisplay::Picture => EnetFileDisplay::Picture,
        file::FileDisplay::Video => EnetFileDisplay::Video,
        file::FileDisplay::Audio => EnetFileDisplay::Audio,
        file::FileDisplay::Download => EnetFileDisplay::Download,
    };
    EnetShownType { display, content_type: content_type.into() }
}

/// A sender's file name as it is shown and as a device writes it. Two names
/// can come out the same: every opened copy gets a folder of its own.
#[uniffi::export]
pub fn clean_file_name(name: String) -> String {
    file::clean_file_name(&name)
}

// --- messages ------------------------------------------------------------

/// `EnetSealStatus` and `wrongMessage`: sealed for another tree, or by
/// another sender than the row says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EnetMessageStatus {
    Plain,
    Opened,
    NoKey,
    Unsupported,
    Malformed,
    Refused,
    WrongMessage,
}

impl From<message::MessageStatus> for EnetMessageStatus {
    fn from(s: message::MessageStatus) -> Self {
        use message::MessageStatus as S;
        match s {
            S::Plain => Self::Plain,
            S::Opened => Self::Opened,
            S::NoKey => Self::NoKey,
            S::Unsupported => Self::Unsupported,
            S::Malformed => Self::Malformed,
            S::Refused => Self::Refused,
            S::WrongMessage => Self::WrongMessage,
        }
    }
}

impl From<EnetMessageStatus> for message::MessageStatus {
    fn from(s: EnetMessageStatus) -> Self {
        use EnetMessageStatus as S;
        match s {
            S::Plain => Self::Plain,
            S::Opened => Self::Opened,
            S::NoKey => Self::NoKey,
            S::Unsupported => Self::Unsupported,
            S::Malformed => Self::Malformed,
            S::Refused => Self::Refused,
            S::WrongMessage => Self::WrongMessage,
        }
    }
}

/// What a message row's content was sealed for, as this install synced it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EnetSealedRow {
    pub root_id: String,
    pub author_kind: String,
    pub author_id: Option<String>,
    pub author_session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EnetOpenedMessage {
    pub status: EnetMessageStatus,
    pub epoch: Option<u32>,
    /// Set for plain and opened only.
    pub text: Option<String>,
    /// With a text: null = the message HAS files and they cannot be opened
    /// (say so beside the text); empty = it has none.
    pub files: Option<Vec<EnetSealedFile>>,
}

/// The `sender` of a session's message; a person's is their `author_id`.
#[uniffi::export]
pub fn session_sender(session_id: String) -> String {
    message::session_sender(&session_id)
}

/// `messages.body` of a message WITH files: `exp-sealed:v2:<epoch>:<b64url>`.
/// One without files keeps `sealBody`. `text` is empty when it is only files.
#[uniffi::export]
pub fn seal_message(
    tree_public_key: String,
    epoch: u32,
    root_id: String,
    sender: String,
    text: String,
    files: Vec<EnetSealedFile>,
) -> Result<String, EnetSealError> {
    Ok(message::seal_message(&tree_public(&tree_public_key)?, epoch, &root_id, &sender, &text, &core_files(files))?)
}

/// Opens any body: plaintext, v1 (text only) and v2 (text and files).
#[uniffi::export]
pub fn open_message(body: String, row: EnetSealedRow, keys: Vec<EnetEpochKey>) -> Result<EnetOpenedMessage, EnetError> {
    let row = message::SealedRow {
        root_id: row.root_id,
        author_kind: row.author_kind,
        author_id: row.author_id,
        author_session_id: row.author_session_id,
    };
    let opened = message::open_message(&body, &row, &epoch_keys(keys)?);
    Ok(EnetOpenedMessage {
        status: opened.status.into(),
        epoch: opened.epoch,
        text: opened.text,
        files: opened.files.map(|files| files.into_iter().map(Into::into).collect()),
    })
}

// --- cards ---------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EnetOpenedFileCard {
    pub status: EnetMessageStatus,
    pub epoch: Option<u32>,
    /// JSON: the full card (plain / opened) or the clear part alone.
    pub card_json: String,
    /// As in `EnetOpenedMessage`.
    pub files: Option<Vec<EnetSealedFile>>,
    /// The attachment ids of `files` that came with the answer; the others
    /// belong to the card itself.
    pub answer_files: Vec<String>,
}

/// `messages.card` of a card or an answer WITH files (JSON in, JSON out). One
/// without files keeps `sealCard`. Whoever answers passes the card's own
/// files again.
#[uniffi::export]
pub fn seal_file_card(
    tree_public_key: String,
    epoch: u32,
    root_id: String,
    card_json: String,
    files: Vec<EnetSealedFile>,
    answer_files: Vec<String>,
) -> Result<String, EnetSealError> {
    let card = message::parse_host_json(&card_json).ok_or(EnetSealError::Card)?;
    let sealed = message::seal_file_card(&tree_public(&tree_public_key)?, epoch, &root_id, &card, &core_files(files), &answer_files)?;
    Ok(sealed.to_string())
}

/// The clear part of a card with files (JSON).
#[uniffi::export]
pub fn clear_file_card(card_json: String) -> Result<String, EnetSealError> {
    let card = message::parse_host_json(&card_json).ok_or(EnetSealError::Card)?;
    Ok(serde_json::Value::Object(message::clear_file_card(&card)?).to_string())
}

/// As `openCard`, for v1 and v2. `root_id` = the row's tree.
#[uniffi::export]
pub fn open_file_card(card_json: String, root_id: String, keys: Vec<EnetEpochKey>) -> Result<EnetOpenedFileCard, EnetError> {
    let card: serde_json::Value = serde_json::from_str(&card_json).map_err(|_| crate::invalid("the card is not JSON"))?;
    let opened = message::open_file_card(&card, &root_id, &epoch_keys(keys)?);
    Ok(EnetOpenedFileCard {
        status: opened.status.into(),
        epoch: opened.epoch,
        card_json: opened.card.to_string(),
        files: opened.files.map(|files| files.into_iter().map(Into::into).collect()),
        answer_files: opened.answer_files,
    })
}

// --- what a message shows, what a sender keeps ---------------------------

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EnetShownFile {
    pub file: EnetSealedFile,
    /// The row no longer names its attachment: no longer available.
    pub gone: bool,
}

/// What a message shows for each of its files (`attachment_ids` = the row's).
#[uniffi::export]
pub fn shown_files(files: Vec<EnetSealedFile>, attachment_ids: Option<Vec<String>>) -> Vec<EnetShownFile> {
    message::shown_files(&core_files(files), attachment_ids.as_deref())
        .into_iter()
        .map(|shown| EnetShownFile { file: shown.file.into(), gone: shown.gone })
        .collect()
}

/// The sender may drop its keys and originals: the message or card it got
/// BACK opened with this `status` and holds exactly the files it sealed, each
/// still named by the row.
#[uniffi::export]
pub fn sender_may_forget(
    sent: Vec<EnetSealedFile>,
    status: EnetMessageStatus,
    files: Option<Vec<EnetSealedFile>>,
    attachment_ids: Option<Vec<String>>,
) -> bool {
    let files = files.map(core_files);
    message::sender_may_forget(&core_files(sent), status.into(), files.as_deref(), attachment_ids.as_deref())
}
