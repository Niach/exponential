//! The files of encrypted messages and cards, as an agent gets them
//! (#EXP-2969, `packages/domain-contract/fixtures/sealed-file.json`): the
//! text lists each as its `/api/attachments/<id>` line, as it lists a file
//! that is not encrypted, and [`ChatFiles::local_copy`] makes that line a
//! path on this computer (`steer::attachment_localizer`, the gateway's
//! `attachments get`).
//!
//! What opens a file (its key) came inside its message. This process keeps
//! it in memory per chat ([`remember`]); a file it does not know is looked
//! up by its message (`attachments.sealedMessage`). A session gets its own
//! chat's; another chat's only where the gateway lets it read those
//! (`SealingTransform::with_other_chats`).

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use api::trpc::TrpcClient;
use enet_core::sealed_file::{clean_file_name, file_display, open_file, sealed_file_bytes, FileDisplay};
use enet_core::sealed_message::{
    is_attachment_id, shown_files, MessageStatus, OpenedFileCard, OpenedMessage, SealedFile, SealedRow, ShownFile, FILES_REFUSED_TEXT,
};
pub use enet_core::sealed_message::carries_files as has_files;
use serde_json::{json, Value};

/// The files of a card, as whoever seals the card again passes them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CardFiles {
    pub files: Vec<SealedFile>,
    /// Those that came with the answer (attachment ids).
    pub answers: Vec<String>,
}

/// Only how many: a file's name and key are never written anywhere.
impl std::fmt::Debug for CardFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CardFiles({}, {} of the answer)", self.files.len(), self.answers.len())
    }
}

/// An opened card's line about its files (refused, no longer available), in
/// the agent's copy only.
pub const FILES_NOTE: &str = "filesNote";

/// A file as its message lists it.
#[derive(Clone)]
struct KnownFile {
    file: SealedFile,
    /// The message's row names it as well. Not so for a message whose row is
    /// not known here: that is the sender's word alone.
    listed: bool,
}

/// By (root, attachment).
type Known = HashMap<(String, String), KnownFile>;
static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Default::default);
/// Past this the memory starts over: a file is then looked up again.
const KNOWN_KEPT: usize = 4096;

fn known() -> std::sync::MutexGuard<'static, Known> {
    KNOWN.lock().unwrap_or_else(|p| p.into_inner())
}

/// `files` are the ones the row names, or (not `listed`) those of a message
/// whose row is not known here. The first a row names stays: another message
/// that holds the same attachment id changes nothing.
fn remember(root_id: &str, files: &[SealedFile], listed: bool) {
    let mut known = known();
    if known.len() + files.len() > KNOWN_KEPT {
        known.clear();
    }
    for file in files {
        let key = (root_id.to_string(), file.object.attachment_id.clone());
        if known.get(&key).is_none_or(|before| listed && !before.listed) {
            known.insert(key, KnownFile { file: file.clone(), listed });
        }
    }
}

/// Sign-out: the keys go.
pub fn forget() {
    known().clear();
    rows().clear();
}

/// The rows of the bodies with files this process read: a session's brief
/// quotes its first message's body without them.
static ROWS: Mutex<Vec<KnownRow>> = Mutex::new(Vec::new());
const ROWS_KEPT: usize = 64;
/// The body, its row, the row's attachment ids (`None` = not known).
type KnownRow = (String, SealedRow, Option<Vec<String>>);

fn rows() -> std::sync::MutexGuard<'static, Vec<KnownRow>> {
    ROWS.lock().unwrap_or_else(|p| p.into_inner())
}

pub(crate) fn note_row(body: &str, row: &SealedRow, attachment_ids: Option<&[String]>) {
    if !has_files(Some(body), None) {
        return;
    }
    let mut rows = rows();
    rows.retain(|(known, ..)| known != body);
    rows.push((body.to_string(), row.clone(), attachment_ids.map(<[String]>::to_vec)));
    let excess = rows.len().saturating_sub(ROWS_KEPT);
    rows.drain(..excess);
}

/// A brief's sealed request ([`has_files`]) as the agent's text, opened as
/// the row it stands in: the synced one, else the one the server names for
/// its first file, when that row holds this very body. `None` = it does not
/// open, or its row is not known. The flag = its key was missing.
pub fn request_text(root_id: &str, body: &str, trpc: Option<&TrpcClient>) -> (bool, Option<String>) {
    let row = rows().iter().find(|(known, ..)| known == body).map(|(_, row, stored)| (row.clone(), stored.clone()));
    let row = match row {
        Some(row) => row,
        None => match row_of(root_id, body, trpc) {
            Ok(row) => row,
            Err(no_key) => return (no_key, None),
        },
    };
    let opened = crate::sealing::open_file_body(&row.0, body);
    (opened.status == MessageStatus::NoKey, agent_text(root_id, opened, row.1.as_deref()))
}

/// `Err` = whether the key was missing.
fn row_of(root_id: &str, body: &str, trpc: Option<&TrpcClient>) -> Result<(SealedRow, Option<Vec<String>>), bool> {
    let trpc = trpc.ok_or(false)?;
    // Only to learn a file's id: nothing of this is shown.
    let of_kind = |kind: &str| {
        let row = SealedRow { root_id: root_id.to_string(), author_kind: kind.to_string(), author_id: None, author_session_id: None };
        crate::sealing::open_file_body(&row, body)
    };
    let mut opened = of_kind("user");
    if opened.status == MessageStatus::WrongMessage {
        opened = of_kind("agent");
    }
    let no_key = opened.status == MessageStatus::NoKey;
    let files = opened.files.unwrap_or_default();
    let first = files.first().ok_or(no_key)?;
    let row = api::attachments::sealed_message(trpc, &first.object.attachment_id).map_err(|_| false)?;
    if row.root_id != root_id || row.body.as_deref() != Some(body) {
        return Err(false);
    }
    let stored = row.attachment_ids.clone().unwrap_or_default();
    Ok((sealed_row(&row), Some(stored)))
}

fn sealed_row(row: &api::attachments::SealedMessageRow) -> SealedRow {
    SealedRow {
        root_id: row.root_id.clone(),
        author_kind: row.author_kind.clone(),
        author_id: row.author_id.clone(),
        author_session_id: row.author_session_id.clone(),
    }
}

/// `stored` = the row's attachment ids; `None` = this reader has no row.
fn shown(files: &[SealedFile], stored: Option<&[String]>) -> (Vec<SealedFile>, usize) {
    let own: Vec<String>;
    let stored = match stored {
        Some(stored) => stored,
        None => {
            own = files.iter().map(|file| file.object.attachment_id.clone()).collect();
            &own
        }
    };
    let (gone, here): (Vec<ShownFile>, Vec<ShownFile>) = shown_files(files, Some(stored)).into_iter().partition(|file| file.gone);
    (here.into_iter().map(|file| file.file).collect(), gone.len())
}

/// The server's line for the files a message lost (`goneFilesLine`,
/// apps/web/src/lib/sessions/gone-files.ts).
fn gone_line(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("(1 attached file is no longer available.)".into()),
        count => Some(format!("({count} attached files are no longer available.)")),
    }
}

fn is_picture(file: &SealedFile) -> bool {
    file_display(&file.content_type).0 == FileDisplay::Picture
}

/// An opened message as its text: the files it holds as attachment lines
/// (one the text already names is not repeated), or the line that they do
/// not open. `None` = the message itself did not open.
pub fn agent_text(root_id: &str, opened: OpenedMessage, stored: Option<&[String]>) -> Option<String> {
    let text = opened.text?;
    let Some(files) = opened.files else { return Some(join(&text, FILES_REFUSED_TEXT)) };
    if files.is_empty() {
        return Some(text);
    }
    let (here, gone) = shown(&files, stored);
    remember(root_id, &here, stored.is_some());
    let listed: Vec<&SealedFile> =
        here.iter().filter(|file| !text.contains(&format!("/api/attachments/{}", file.object.attachment_id))).collect();
    let (pictures, others): (Vec<&SealedFile>, Vec<&SealedFile>) = listed.into_iter().partition(|file| is_picture(file));
    let pictures: Vec<String> = pictures.iter().map(|file| file.object.attachment_id.clone()).collect();
    let others: Vec<domain::image_message::SteerFile> = others
        .iter()
        .map(|file| domain::image_message::SteerFile { id: file.object.attachment_id.clone(), name: clean_file_name(&file.name) })
        .collect();
    let mut out = if pictures.is_empty() && others.is_empty() {
        text
    } else {
        domain::image_message::build_steer_message(&text, &pictures, &others)
    };
    if let Some(line) = gone_line(gone) {
        out = join(&out, &line);
    }
    Some(out)
}

fn join(text: &str, line: &str) -> String {
    match text.trim_end() {
        "" => line.to_string(),
        text => format!("{text}\n\n{line}"),
    }
}

/// An opened card as the agent reads it: the files of its ANSWER in the
/// form of an answer's attachments that are not encrypted, [`FILES_NOTE`]
/// for those that are not there. Beside it the card's files for whoever
/// seals it again; `None` = they do not open.
pub fn agent_card(root_id: &str, opened: OpenedFileCard, stored: Option<&[String]>) -> (Value, Option<CardFiles>) {
    let OpenedFileCard { status, mut card, files, answer_files, .. } = opened;
    if status != MessageStatus::Opened {
        return (card, None);
    }
    let Some(fields) = card.as_object_mut() else { return (card, None) };
    let Some(files) = files else {
        fields.remove("answerAttachments");
        fields.insert(FILES_NOTE.into(), FILES_REFUSED_TEXT.into());
        return (card, None);
    };
    if files.is_empty() {
        return (card, Some(CardFiles::default()));
    }
    fields.remove("answerAttachments");
    fields.remove(FILES_NOTE);
    let (here, gone) = shown(&files, stored);
    remember(root_id, &here, stored.is_some());
    let answers: Vec<Value> = here
        .iter()
        .filter(|file| answer_files.contains(&file.object.attachment_id))
        .map(|file| json!({ "id": file.object.attachment_id, "name": clean_file_name(&file.name), "image": is_picture(file) }))
        .collect();
    if !answers.is_empty() {
        fields.insert("answerAttachments".into(), answers.into());
    }
    if let Some(line) = gone_line(gone) {
        fields.insert(FILES_NOTE.into(), line.into());
    }
    (card, Some(CardFiles { files, answers: answer_files }))
}

/// A file opened onto this computer.
#[derive(Clone, PartialEq, Eq)]
pub struct LocalFile {
    pub path: PathBuf,
    /// The cleaned name.
    pub name: String,
    pub content_type: &'static str,
    pub size: u64,
}

/// Why [`ChatFiles::look_up`] has no file.
enum NotFound {
    /// The server names no message for it (or can't be asked).
    NoRow(String),
    Refused(&'static str),
}

impl From<NotFound> for String {
    fn from(why: NotFound) -> Self {
        match why {
            NotFound::NoRow(err) => err,
            NotFound::Refused(why) => why.to_string(),
        }
    }
}

/// Opens files for ONE session into the account's private folder
/// ([`api::chat_files`]).
#[derive(Clone)]
pub struct ChatFiles {
    pub trpc: Arc<TrpcClient>,
    pub data_dir: PathBuf,
    pub account_id: String,
    pub session_id: String,
    /// `None` = asked of the keyring when a file is.
    pub root_id: Option<String>,
}

impl ChatFiles {
    /// Whether this attachment is known to be one of the chat's encrypted
    /// files (its message's row names it).
    pub fn knows(&self, attachment_id: &str) -> bool {
        let attachment_id = attachment_id.to_ascii_lowercase();
        let known_id = known().keys().any(|(_, id)| *id == attachment_id);
        known_id && known().get(&(self.root(), attachment_id)).is_some_and(|known| known.listed)
    }

    fn root(&self) -> String {
        let root = self.root_id.clone().or_else(|| crate::sealing::root_of(&self.session_id));
        root.unwrap_or_else(|| self.session_id.clone())
    }

    /// The opened copy of an encrypted file of this session's chat, made now
    /// if there is none. The error names neither the file nor its key.
    /// Blocking (a download).
    pub fn local_copy(&self, attachment_id: &str) -> Result<LocalFile, String> {
        self.copy_of(attachment_id, false)
    }

    /// [`Self::local_copy`], or that of another chat's file: for a caller
    /// the server has told that the file is there for it to read.
    pub fn local_copy_of_any_chat(&self, attachment_id: &str) -> Result<LocalFile, String> {
        self.copy_of(attachment_id, true)
    }

    fn copy_of(&self, attachment_id: &str, any_chat: bool) -> Result<LocalFile, String> {
        let attachment_id = attachment_id.to_ascii_lowercase();
        if !is_attachment_id(&attachment_id) {
            return Err("not an attachment id".into());
        }
        let root = self.root();
        let remembered = known().get(&(root.clone(), attachment_id.clone())).cloned();
        let file = match remembered {
            Some(known) if known.listed => known.file,
            // A direct message can be ahead of its row: its word counts only
            // where the server names no message for the file.
            remembered => match (self.look_up(&root, &attachment_id, any_chat), remembered) {
                (Err(NotFound::NoRow(_)), Some(known)) => return self.open_copy(&attachment_id, &known.file),
                (found, _) => return self.open_copy(&attachment_id, &found?),
            },
        };
        self.open_copy(&attachment_id, &file).or_else(|err| match self.look_up(&root, &attachment_id, any_chat) {
            Ok(found) if found != file => self.open_copy(&attachment_id, &found),
            _ => Err(err),
        })
    }

    fn open_copy(&self, attachment_id: &str, file: &SealedFile) -> Result<LocalFile, String> {
        let entry = &file.object.entry;
        let local = |path: PathBuf| LocalFile {
            path,
            name: clean_file_name(&file.name),
            content_type: file_display(&file.content_type).1,
            size: entry.size,
        };
        let io = |err: std::io::Error| format!("the folder for opened files: {err}");
        let target = |open: &api::chat_files::Opening| {
            open.file_dir(&self.session_id, attachment_id).map(|dir| dir.join(clean_file_name(&file.name))).map_err(io)
        };
        {
            let open = api::chat_files::opening(&self.data_dir, &self.account_id).map_err(io)?;
            let path = target(&open)?;
            // It has its name only since its last block verified.
            if std::fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() == entry.size) {
                api::chat_files::handed(&path);
                return Ok(local(path));
            }
        }
        let download = api::chat_files::download(&self.data_dir, &self.account_id).map_err(io)?;
        let source = download.path();
        let mut out = OpenOptions::new().write(true).create_new(true).open(&source).map_err(io)?;
        api::attachments::copy_sealed(&self.trpc, attachment_id, sealed_file_bytes(entry.size), &mut out).map_err(|err| err.to_string())?;
        drop(out);
        // From here on bytes are readable: a sign-out waits for this, or this
        // finds the folder gone.
        let open = api::chat_files::opening(&self.data_dir, &self.account_id).map_err(io)?;
        let path = target(&open)?;
        open_file(entry, &source, &path).map_err(|err| format!("the file can't be opened: {err}"))?;
        api::chat_files::handed(&path);
        Ok(local(path))
    }

    /// The file as its message lists it, asked of the server by attachment:
    /// a message of `root_id`'s chat, or of `any_chat`. What it finds
    /// replaces what was remembered.
    fn look_up(&self, root_id: &str, attachment_id: &str, any_chat: bool) -> Result<SealedFile, NotFound> {
        let row = api::attachments::sealed_message(&self.trpc, attachment_id).map_err(|err| NotFound::NoRow(err.to_string()))?;
        if row.root_id != root_id && !any_chat {
            return Err(NotFound::Refused("the file belongs to another chat"));
        }
        let mut files = Vec::new();
        if has_files(row.body.as_deref(), None) {
            files.extend(crate::sealing::open_file_body(&sealed_row(&row), row.body.as_deref().unwrap_or_default()).files.unwrap_or_default());
        }
        if let Some(card) = row.card.as_ref().filter(|card| has_files(None, Some(card))) {
            files.extend(crate::sealing::open_file_card(&row.root_id, card).files.unwrap_or_default());
        }
        let (here, _) = shown(&files, Some(row.attachment_ids.as_deref().unwrap_or_default()));
        let found = here.iter().find(|file| file.object.attachment_id == attachment_id).cloned();
        let found = found.ok_or(NotFound::Refused("its message doesn't open here, or doesn't hold this file"))?;
        known().remove(&(row.root_id.clone(), attachment_id.to_string()));
        remember(&row.root_id, std::slice::from_ref(&found), true);
        remember(&row.root_id, &here, true);
        Ok(found)
    }
}

/// The sessions whose agent is at work in this process.
static TURNS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn turns() -> std::sync::MutexGuard<'static, Vec<String>> {
    TURNS.lock().unwrap_or_else(|p| p.into_inner())
}

/// The engine: a turn of `session_id` starts or is over.
pub fn note_turn(session_id: &str, running: bool) {
    let mut turns = turns();
    turns.retain(|id| id != session_id);
    if running {
        turns.push(session_id.to_string());
    }
}

/// How often a host looks for copies nobody was handed for
/// [`api::chat_files::KEPT`].
const EXPIRY_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
static EXPIRED: Mutex<Option<SystemTime>> = Mutex::new(None);

/// The hosts' sweep calls this every few minutes: the first time and then
/// once a day the copies go that were last handed to their agent too long
/// ago (`attachments get` makes one again), never those of a session in a
/// turn, here or in the other host process (`rows` = the synced sessions).
pub fn expire(data_dir: &Path, rows: &[domain::rows::SessionRow]) {
    let now = SystemTime::now();
    {
        let mut last = EXPIRED.lock().unwrap_or_else(|p| p.into_inner());
        if last.is_some_and(|at| now.duration_since(at).is_ok_and(|ago| ago < EXPIRY_EVERY)) {
            return;
        }
        *last = Some(now);
    }
    let gone = api::chat_files::expire(data_dir, now, |session| in_turn(data_dir, rows, session));
    if gone > 0 {
        log::info!("chat files: {gone} copies nobody used for a while are gone");
    }
}

fn in_turn(data_dir: &Path, rows: &[domain::rows::SessionRow], session_id: &str) -> bool {
    if turns().iter().any(|id| id == session_id) {
        return true;
    }
    match rows.iter().find(|row| row.id == session_id) {
        Some(row) => row.status.as_deref() == Some(domain::contract::SESSION_STATUS_RUNNING),
        // Not synced here: whoever runs it knows.
        None => crate::run_registry::live_host_runs(data_dir).iter().any(|(id, _)| id == session_id),
    }
}

/// A session's folder in the account's private one, made now: what a
/// sandboxed session is shown (it exists before its first file).
pub fn session_dir(data_dir: &Path, account_id: &str, session_id: &str) -> Option<PathBuf> {
    api::chat_files::session_dir(data_dir, account_id, session_id)
        .map_err(|err| log::warn!("chat files: no folder for session {session_id}: {err}"))
        .ok()
}

#[cfg(test)]
mod tests;
