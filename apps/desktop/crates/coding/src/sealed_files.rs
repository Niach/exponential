//! The files of encrypted messages and cards, as an agent gets them
//! (#EXP-2969, `packages/domain-contract/fixtures/sealed-file.json`): the
//! text lists each as its `/api/attachments/<id>` line, as it lists a file
//! that is not encrypted, and [`ChatFiles::local_copy`] makes that line a
//! path on this computer (`steer::attachment_localizer`, the gateway's
//! `attachments get`).
//!
//! What opens a file (its key) came inside its message. This process keeps
//! it in memory per chat ([`remember`]); a file it does not know is looked
//! up by its message (`attachments.sealedMessage`), and only a session of
//! that same chat gets it.
//!
//! [`ChatFiles::local_copy`] is the one way a file reaches an agent, and asks
//! [`may_give`] each time. [`forget_chats`] drops what opens files: one is
//! opened after that only from its stored message again.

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

/// Which chats' files were dropped, and when: an open that began before keeps
/// and hands out nothing.
#[derive(Default)]
pub struct Drops {
    count: u64,
    all: u64,
    /// By root, in lower case.
    chats: HashMap<String, u64>,
}

impl Drops {
    /// Taken before a message is opened, for [`Self::since`].
    pub fn now(&self) -> u64 {
        self.count
    }

    /// `None` = every chat.
    pub fn note(&mut self, roots: Option<&[String]>) {
        self.count += 1;
        match roots {
            None => {
                self.all = self.count;
                self.chats.clear();
            }
            Some(roots) => self.chats.extend(roots.iter().map(|root| (root.to_ascii_lowercase(), self.count))),
        }
    }

    pub fn since(&self, root_id: &str, then: u64) -> bool {
        self.all > then || self.chats.get(&root_id.to_ascii_lowercase()).is_some_and(|at| *at > then)
    }
}

/// Whether `root_id` is one of `roots` (`None` = every chat).
pub fn is_among(roots: Option<&[String]>, root_id: &str) -> bool {
    roots.is_none_or(|roots| roots.iter().any(|root| root.eq_ignore_ascii_case(root_id)))
}

/// What this process keeps of the files it read about.
#[derive(Default)]
struct Memory {
    /// By (root, attachment).
    known: HashMap<(String, String), KnownFile>,
    /// The rows of the bodies with files this process read: a session's brief
    /// quotes its first message's body without them.
    rows: Vec<KnownRow>,
    drops: Drops,
}

static MEMORY: LazyLock<Mutex<Memory>> = LazyLock::new(Default::default);
/// Past this the memory starts over: a file is then looked up again.
const KNOWN_KEPT: usize = 4096;
const ROWS_KEPT: usize = 64;
/// The body, its row, the row's attachment ids (`None` = not known).
type KnownRow = (String, SealedRow, Option<Vec<String>>);

fn memory() -> std::sync::MutexGuard<'static, Memory> {
    MEMORY.lock().unwrap_or_else(|p| p.into_inner())
}

/// Taken before a message or card is opened; [`agent_text`] and
/// [`agent_card`] keep nothing of it when its chat was dropped since.
pub fn now() -> u64 {
    memory().drops.now()
}

/// `files` are the ones the row names, or (not `listed`) those of a message
/// whose row is not known here. The first a row names stays: another message
/// that holds the same attachment id changes nothing.
fn remember(since: u64, root_id: &str, files: &[SealedFile], listed: bool) {
    let mut memory = memory();
    if memory.drops.since(root_id, since) {
        return;
    }
    let known = &mut memory.known;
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

/// Drops what opens the files of `roots` (`None` = of every chat), also from
/// the opens that run: none of them hands out a file any more. Copies on disk
/// stay; they too are handed out only once the file's message opened again.
pub fn forget_chats(roots: Option<&[String]>) {
    let mut memory = memory();
    memory.drops.note(roots);
    memory.known.retain(|(root, _), _| !is_among(roots, root));
    memory.rows.retain(|(_, row, _)| !is_among(roots, &row.root_id));
}

/// Sign-out: the keys go.
pub fn forget() {
    forget_chats(None);
}

/// Asked each time a file of the chat `root_id` is about to be handed to the
/// agent of `session_id`: before anything is looked up, and again right
/// before its path is given. `Err` = it gets none.
pub fn may_give(root_id: &str, session_id: &str) -> Result<(), &'static str> {
    #[cfg(test)]
    tests::asked(root_id, session_id)?;
    let _ = (root_id, session_id);
    Ok(())
}

pub(crate) fn note_row(since: u64, body: &str, row: &SealedRow, attachment_ids: Option<&[String]>) {
    if !has_files(Some(body), None) {
        return;
    }
    let mut memory = memory();
    if memory.drops.since(&row.root_id, since) {
        return;
    }
    let rows = &mut memory.rows;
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
    let since = now();
    let row = memory().rows.iter().find(|(known, ..)| known == body).map(|(_, row, stored)| (row.clone(), stored.clone()));
    let row = match row {
        Some(row) => row,
        None => match row_of(root_id, body, trpc) {
            Ok(row) => row,
            Err(no_key) => return (no_key, None),
        },
    };
    let opened = crate::sealing::open_file_body(&row.0, body);
    (opened.status == MessageStatus::NoKey, agent_text(root_id, opened, row.1.as_deref(), since))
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
/// not open. `None` = the message itself did not open. `since` = [`now`],
/// before it was opened.
pub fn agent_text(root_id: &str, opened: OpenedMessage, stored: Option<&[String]>, since: u64) -> Option<String> {
    let text = opened.text?;
    let Some(files) = opened.files else { return Some(join(&text, FILES_REFUSED_TEXT)) };
    if files.is_empty() {
        return Some(text);
    }
    let (here, gone) = shown(&files, stored);
    remember(since, root_id, &here, stored.is_some());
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
/// seals it again; `None` = they do not open. `since` as in [`agent_text`].
pub fn agent_card(root_id: &str, opened: OpenedFileCard, stored: Option<&[String]>, since: u64) -> (Value, Option<CardFiles>) {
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
    remember(since, root_id, &here, stored.is_some());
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

/// Opens the files of ONE session's chat into the account's private folder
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
        let known_id = memory().known.keys().any(|(_, id)| *id == attachment_id);
        known_id && memory().known.get(&(self.root(), attachment_id)).is_some_and(|known| known.listed)
    }

    fn root(&self) -> String {
        let root = self.root_id.clone().or_else(|| crate::sealing::root_of(&self.session_id));
        root.unwrap_or_else(|| self.session_id.clone())
    }

    /// The opened copy of an encrypted file of this session's chat, made now
    /// if there is none. The error names neither the file nor its key.
    /// Blocking (a download).
    pub fn local_copy(&self, attachment_id: &str) -> Result<LocalFile, String> {
        let attachment_id = attachment_id.to_ascii_lowercase();
        if !is_attachment_id(&attachment_id) {
            return Err("not an attachment id".into());
        }
        let root = self.root();
        may_give(&root, &self.session_id)?;
        let (since, remembered) = {
            let memory = memory();
            (memory.drops.now(), memory.known.get(&(root.clone(), attachment_id.clone())).cloned())
        };
        let file = match remembered {
            Some(known) if known.listed => known.file,
            // A direct message can be ahead of its row: its word counts only
            // where the server names no message for the file.
            remembered => match (self.look_up(&root, &attachment_id), remembered) {
                (Err(NotFound::NoRow(_)), Some(known)) => return self.open_copy(since, &root, &attachment_id, &known.file),
                (found, _) => {
                    let (since, file) = found?;
                    return self.open_copy(since, &root, &attachment_id, &file);
                }
            },
        };
        self.open_copy(since, &root, &attachment_id, &file).or_else(|err| {
            if memory().drops.since(&root, since) {
                return Err(err);
            }
            match self.look_up(&root, &attachment_id) {
                Ok((since, found)) if found != file => self.open_copy(since, &root, &attachment_id, &found),
                _ => Err(err),
            }
        })
    }

    /// What opens the file is still there, and its session may have it.
    fn still(&self, since: u64, root_id: &str) -> Result<(), String> {
        if memory().drops.since(root_id, since) {
            return Err("what opens it was dropped meanwhile".into());
        }
        Ok(may_give(root_id, &self.session_id)?)
    }

    /// `since` = [`now`], before `file` was read from its message or the
    /// memory.
    fn open_copy(&self, since: u64, root_id: &str, attachment_id: &str, file: &SealedFile) -> Result<LocalFile, String> {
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
                self.still(since, root_id)?;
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
        self.still(since, root_id)?;
        open_file(entry, &source, &path).map_err(|err| format!("the file can't be opened: {err}"))?;
        if let Err(err) = self.still(since, root_id) {
            let _ = std::fs::remove_file(&path);
            return Err(err);
        }
        api::chat_files::handed(&path);
        Ok(local(path))
    }

    /// The file as its message lists it, asked of the server by attachment.
    /// What it finds replaces what was remembered. Beside it [`now`], before
    /// the message was opened.
    fn look_up(&self, root_id: &str, attachment_id: &str) -> Result<(u64, SealedFile), NotFound> {
        let since = now();
        let row = api::attachments::sealed_message(&self.trpc, attachment_id).map_err(|err| NotFound::NoRow(err.to_string()))?;
        if row.root_id != root_id {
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
        memory().known.remove(&(root_id.to_string(), attachment_id.to_string()));
        remember(since, &row.root_id, std::slice::from_ref(&found), true);
        remember(since, &row.root_id, &here, true);
        Ok((since, found))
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
