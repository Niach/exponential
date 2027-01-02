//! The files of encrypted messages and cards, as the app shows them
//! (#EXP-2969, `packages/domain-contract/fixtures/sealed-file.json`).
//!
//! A row opens where it enters memory ([`open_body`], [`open_card`], called
//! by `sync::sealed`): its text gets the files as the attachment lines a
//! message that is not encrypted has, so every view draws them as it draws
//! those, and [`FILES`] keeps what opens each (its key came inside the
//! message). Whoever loads `/api/attachments/<id>` comes through
//! [`transport`] or [`reader`], which open a known file in memory. Nothing
//! of it is used before its last block verified, and only the system's
//! player gets a copy on disk, in the account's private folder
//! ([`copy_for_player`]). [`forget_chats`] drops what opens files: one is
//! opened after that only from its stored message again.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, RwLock};

use anyhow::anyhow;
use api::attachment_upload::{AttachmentFetchStatus, AttachmentTransport, EncryptedFile, UploadedImage};
use api::TrpcClient;
use coding::sealed_files::{is_among, Drops};
use domain::image_message::SteerFile;
use domain::sealed::{SealState, CARD_FILES_NOTE};
use enet_core::sealed_file::{clean_file_name, file_display, sealed_file_bytes, FileDisplay, FileOpener};
use enet_core::sealed_message::{carries_files, shown_files, OpenedFileCard, OpenedMessage, SealedFile, FILES_REFUSED_TEXT};
use gpui::{App, Window};
use serde_json::{json, Value};

use crate::markdown::image_url::attachment_id_from_src;

/// Stands in for a file its row no longer names: nothing is stored under it,
/// so it reads as any file that is gone.
pub(crate) const GONE_ID: &str = "00000000-0000-0000-0000-000000000000";

fn src_of(id: &str) -> String {
    format!("/api/attachments/{id}")
}

/// The id a RELATIVE attachment src names.
fn id_of(src: &str) -> Option<String> {
    // A poster is a picture of its own, never the file.
    let named = src.starts_with("/api/attachments/") && !src.contains("poster=");
    named.then(|| attachment_id_from_src(src)).flatten().map(str::to_ascii_lowercase)
}

/// `src` without the instance it may be written with.
pub(crate) fn relative<'a>(src: &'a str, instance: Option<&str>) -> &'a str {
    let origin = instance.map(|instance| instance.trim_end_matches('/')).filter(|origin| !origin.is_empty());
    origin.and_then(|origin| src.strip_prefix(origin)).filter(|rest| rest.starts_with('/')).unwrap_or(src)
}

/// Who is signed in: what a file is fetched with and opened into.
#[derive(Clone)]
struct Account {
    id: String,
    data_dir: PathBuf,
    trpc: Arc<TrpcClient>,
}

/// What opens a file, and the counter ([`Files::era`]) from before it was
/// read from its message or the memory: dropped since = it opens nothing.
#[derive(Clone)]
struct Held {
    root: String,
    file: SealedFile,
    era: u64,
}

#[derive(Default)]
struct State {
    account: Option<Account>,
    /// By attachment: the file as its message lists it, only while its row
    /// names it.
    files: HashMap<String, Held>,
    /// The unknown ones asked for, with the keys' counter at the time.
    looked: HashMap<String, u64>,
}

/// The encrypted files this process can open.
#[derive(Default)]
pub(crate) struct Files {
    state: RwLock<State>,
    /// An account left, or chats were dropped: what was begun before opens
    /// and keeps nothing. Written only under `state`'s lock.
    drops: RwLock<Drops>,
    revision: AtomicU64,
    /// Files a lookup found: open views paint again.
    found: AtomicU64,
}

pub(crate) static FILES: LazyLock<Files> = LazyLock::new(Files::default);

/// What a view needs of an encrypted file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Info {
    pub id: String,
    /// The cleaned name.
    pub name: String,
    pub display: FileDisplay,
    pub content_type: &'static str,
    pub size: Option<(f32, f32)>,
}

impl Files {
    fn read(&self) -> std::sync::RwLockReadGuard<'_, State> {
        self.state.read().unwrap_or_else(|p| p.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, State> {
        self.state.write().unwrap_or_else(|p| p.into_inner())
    }

    fn era(&self) -> u64 {
        self.drops.read().unwrap_or_else(|p| p.into_inner()).now()
    }

    fn dropped(&self, root: &str, era: u64) -> bool {
        self.drops.read().unwrap_or_else(|p| p.into_inner()).since(root, era)
    }

    fn drop_chats(&self, roots: Option<&[String]>) {
        self.drops.write().unwrap_or_else(|p| p.into_inner()).note(roots);
        self.revision.fetch_add(1, Ordering::SeqCst);
    }

    fn forget_chats(&self, roots: Option<&[String]>) {
        let mut state = self.write();
        self.drop_chats(roots);
        state.files.retain(|_, held| !is_among(roots, &held.root));
        state.looked.clear();
    }

    fn start(&self, account: Account) {
        let mut state = self.write();
        if state.account.as_ref().is_some_and(|known| known.id != account.id) {
            self.drop_chats(None);
            *state = State::default();
        }
        state.account = Some(account);
    }

    fn close(&self) {
        let mut state = self.write();
        self.drop_chats(None);
        *state = State::default();
    }

    /// Keeps what opens `files` of the chat `root`, unless the account
    /// changed or the chat was dropped since `era`. The first a row
    /// names stays: another message that holds the same attachment id changes
    /// nothing. `asked` = the one the server named this message for: it
    /// replaces what was kept.
    fn keep(&self, era: u64, root: &str, files: Vec<SealedFile>, asked: Option<&str>) {
        if files.is_empty() {
            return;
        }
        let mut state = self.write();
        if self.dropped(root, era) || state.account.is_none() {
            return;
        }
        let mut new = false;
        for file in files {
            let id = file.object.attachment_id.clone();
            if asked == Some(id.as_str()) || !state.files.contains_key(&id) {
                let held = Held { root: root.to_string(), file: file.clone(), era };
                new |= state.files.insert(id, held).is_none_or(|before| before.file != file);
            }
        }
        if new {
            self.revision.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn get(&self, id: &str) -> Option<Held> {
        self.read().files.get(id).cloned()
    }

    fn info(&self, src: &str) -> Option<Info> {
        let id = id_of(src)?;
        let state = self.read();
        let file = &state.files.get(&id)?.file;
        let (display, content_type) = file_display(&file.content_type);
        let size = file.width.zip(file.height).filter(|(w, h)| *w > 0 && *h > 0).map(|(w, h)| (w as f32, h as f32));
        Some(Info { name: clean_file_name(&file.name), display, content_type, size, id })
    }

    /// The bytes of `file`, all of them or none. One that does not open is
    /// asked for once more.
    fn open(&self, trpc: &TrpcClient, held: &Held) -> anyhow::Result<Vec<u8>> {
        self.or_ask(trpc, held, |held| self.open_once(trpc, held))
    }

    fn or_ask<T>(&self, trpc: &TrpcClient, held: &Held, open: impl Fn(&Held) -> anyhow::Result<T>) -> anyhow::Result<T> {
        open(held).or_else(|err| {
            // Gone, or dropped meanwhile: nothing to ask.
            if self.dropped(&held.root, held.era) || err.downcast_ref() == Some(&AttachmentFetchStatus(404)) {
                return Err(err);
            }
            match self.look_up(trpc, &held.file.object.attachment_id) {
                Some(found) if found.file != held.file => open(&found),
                _ => Err(err),
            }
        })
    }

    fn open_once(&self, trpc: &TrpcClient, held: &Held) -> anyhow::Result<Vec<u8>> {
        struct Opening<'a> {
            files: &'a Files,
            held: &'a Held,
            opener: FileOpener,
            out: Vec<u8>,
        }
        impl io::Write for Opening<'_> {
            fn write(&mut self, stored: &[u8]) -> io::Result<usize> {
                // Signed out or dropped meanwhile: the rest is not fetched.
                if self.files.dropped(&self.held.root, self.held.era) {
                    return Err(io::Error::other("stopped"));
                }
                self.opener.update(stored, &mut self.out).map_err(|err| io::Error::other(err.as_str()))?;
                Ok(stored.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let refused = || anyhow!(FILES_REFUSED_TEXT);
        let (id, entry) = (&held.file.object.attachment_id, &held.file.object.entry);
        let stored = sealed_file_bytes(entry.size);
        let opener = FileOpener::new(entry, stored).map_err(|_| refused())?;
        let mut opening = Opening { files: self, held, opener, out: Vec::new() };
        api::attachments::copy_sealed(trpc, id, stored, &mut opening).map_err(|err| fetch_error(err, id))?;
        let Opening { opener, out, .. } = opening;
        opener.finish().map_err(|_| refused())?;
        if self.dropped(&held.root, held.era) {
            return Err(refused());
        }
        Ok(out)
    }

    /// Asks the server for the message that carries `id` and keeps its
    /// files. `None` = there is none, or it does not open here. Blocking.
    fn look_up(&self, trpc: &TrpcClient, id: &str) -> Option<Held> {
        let era = self.era();
        let row = api::attachments::sealed_message(trpc, id).ok()?;
        let mut files = Vec::new();
        if carries_files(row.body.as_deref(), None) {
            let author = sync::sealed::SealedRow {
                root_id: row.root_id.clone(),
                author_kind: row.author_kind.clone(),
                author_id: row.author_id.clone(),
                author_session_id: row.author_session_id.clone(),
            };
            files.extend(coding::sealing::open_file_body(&author, row.body.as_deref().unwrap_or_default()).files.unwrap_or_default());
        }
        if let Some(card) = row.card.as_ref().filter(|card| carries_files(None, Some(card))) {
            files.extend(coding::sealing::open_file_card(&row.root_id, card).files.unwrap_or_default());
        }
        let files = here(&files, row.attachment_ids.as_deref().unwrap_or_default());
        let found = files.iter().find(|file| file.object.attachment_id == id).cloned();
        self.keep(era, &row.root_id, files, Some(id));
        if found.is_some() {
            self.found.fetch_add(1, Ordering::SeqCst);
        }
        found.map(|file| Held { root: row.root_id, file, era })
    }
}

/// A failed download: a file that is gone stays told from one that does not
/// open.
fn fetch_error(err: api::ApiError, id: &str) -> anyhow::Error {
    match err {
        api::ApiError::Http { status, .. } => AttachmentFetchStatus(status).into(),
        // The stored bytes are not the ones the message lists.
        api::ApiError::Io(_) | api::ApiError::Decode(_) => {
            log::warn!("[sealed files] {id} doesn't open");
            anyhow!(FILES_REFUSED_TEXT)
        }
        err => err.into(),
    }
}

/// The files the row still names.
fn here(files: &[SealedFile], stored: &[String]) -> Vec<SealedFile> {
    shown_files(files, Some(stored)).into_iter().filter(|file| !file.gone).map(|file| file.file).collect()
}

// --- rows entering memory ---------------------------------------------------

/// An opened body as the app shows it. `stored` = the attachments its row
/// names, `None` = not known (a chat list's digest): every file is listed
/// then, and none kept. `era` = [`era`], before it was opened.
pub(crate) fn open_body(era: u64, root: &str, opened: OpenedMessage, stored: Option<&[String]>) -> (Option<SealState>, Option<String>) {
    FILES.open_body(era, root, opened, stored)
}

/// The same for a card: its answer's files in the form of an answer's that
/// are not encrypted, [`CARD_FILES_NOTE`] when its files do not open.
pub(crate) fn open_card(era: u64, root: &str, opened: OpenedFileCard, stored: Option<&[String]>) -> (Option<SealState>, Value) {
    FILES.open_card(era, root, opened, stored)
}

impl Files {
    fn open_body(&self, era: u64, root: &str, opened: OpenedMessage, stored: Option<&[String]>) -> (Option<SealState>, Option<String>) {
        let text = opened.text.map(|text| match &opened.files {
            Some(files) => {
                if let Some(stored) = stored {
                    self.keep(era, root, here(files, stored), None);
                }
                with_files(&text, files, stored)
            }
            None => match text.trim_end() {
                "" => FILES_REFUSED_TEXT.to_string(),
                text => format!("{text}\n\n{FILES_REFUSED_TEXT}"),
            },
        });
        (SealState::from_status(opened.status.as_str()), text)
    }

    fn open_card(&self, era: u64, root: &str, opened: OpenedFileCard, stored: Option<&[String]>) -> (Option<SealState>, Value) {
        let state = SealState::from_status(opened.status.as_str());
        let OpenedFileCard { mut card, files, answer_files, .. } = opened;
        let Some(fields) = card.as_object_mut().filter(|_| state == Some(SealState::Opened)) else { return (state, card) };
        fields.remove("answerAttachments");
        fields.remove(CARD_FILES_NOTE);
        let Some(files) = files else {
            fields.remove("attachmentId");
            fields.insert(CARD_FILES_NOTE.into(), FILES_REFUSED_TEXT.into());
            return (state, card);
        };
        let answers: Vec<Value> = files
            .iter()
            .filter(|file| answer_files.contains(&file.object.attachment_id))
            .map(|file| json!({ "id": file.object.attachment_id, "name": clean_file_name(&file.name), "image": is_picture(file) }))
            .collect();
        if !answers.is_empty() {
            fields.insert("answerAttachments".into(), answers.into());
        }
        // A picture card's own picture is one of its files.
        let listed = |id: &Value| files.iter().any(|file| id.as_str() == Some(&file.object.attachment_id));
        if fields.get("attachmentId").is_some_and(|id| !listed(id)) {
            fields.insert("attachmentId".into(), GONE_ID.into());
        }
        if let Some(stored) = stored {
            self.keep(era, root, here(&files, stored), None);
            for file in files.iter().filter(|file| !stored.contains(&file.object.attachment_id)) {
                replace_id(&mut card, &file.object.attachment_id);
            }
        }
        (state, card)
    }
}

/// Every mention of a file that is gone names [`GONE_ID`] instead.
fn replace_id(value: &mut Value, id: &str) {
    match value {
        Value::String(text) if text.contains(id) => *text = text.replace(id, GONE_ID),
        Value::Array(list) => list.iter_mut().for_each(|value| replace_id(value, id)),
        Value::Object(fields) => fields.values_mut().for_each(|value| replace_id(value, id)),
        _ => {}
    }
}

fn is_picture(file: &SealedFile) -> bool {
    file_display(&file.content_type).0 == FileDisplay::Picture
}

/// `text` with its files below it, in their order; one the text names
/// already is not repeated.
fn with_files(text: &str, files: &[SealedFile], stored: Option<&[String]>) -> String {
    if files.is_empty() {
        return text.to_string();
    }
    let mut text = text.to_string();
    let (mut pictures, mut others) = (Vec::new(), Vec::new());
    for file in files {
        let id = &file.object.attachment_id;
        let gone = stored.is_some_and(|stored| !stored.contains(id));
        let named = text.contains(&src_of(id));
        if gone {
            text = text.replace(&src_of(id), &src_of(GONE_ID));
        }
        if named {
            continue;
        }
        let id = if gone { GONE_ID } else { id }.to_string();
        if is_picture(file) {
            pictures.push(id);
        } else {
            others.push(SteerFile { id, name: clean_file_name(&file.name) });
        }
    }
    if pictures.is_empty() && others.is_empty() {
        return text;
    }
    domain::image_message::build_steer_message(&text, &pictures, &others)
}

/// `text` and whether it ends with the line that its files do not open
/// ([`open_body`]): that line is drawn small, below the text.
pub(crate) fn split_refused(text: &str) -> (&str, bool) {
    match text.strip_suffix(FILES_REFUSED_TEXT) {
        Some("") => ("", true),
        Some(rest) => rest.strip_suffix("\n\n").map_or((text, false), |rest| (rest, true)),
        None => (text, false),
    }
}

// --- the account ------------------------------------------------------------

/// An account's rows are about to enter memory. Called once its keys are the
/// ones that open them.
pub(crate) fn start(account_id: &str, data_dir: PathBuf, trpc: TrpcClient) {
    FILES.start(Account { id: account_id.to_string(), data_dir, trpc: Arc::new(trpc) });
}

/// The account leaves: running opens stop, what opens files goes.
pub(crate) fn close() {
    FILES.close();
}

/// Drops what opens the files of `roots` (`None` = of every chat), also from
/// the opens that run: none of them shows or hands out a file any more. The
/// account stays; a row that opens again brings its files back.
#[allow(dead_code)]
pub(crate) fn forget_chats(roots: Option<&[String]>) {
    FILES.forget_chats(roots);
}

/// Taken before a row is opened: what it names is kept only while the same
/// account is signed in and its chat was not dropped.
pub(crate) fn era() -> u64 {
    FILES.era()
}

/// Moves whenever a view may draw a file differently.
pub(crate) fn revision() -> u64 {
    FILES.revision.load(Ordering::SeqCst)
}

/// Moves when a lookup found a file some view could not draw.
pub(crate) fn found() -> u64 {
    FILES.found.load(Ordering::SeqCst)
}

// --- the views --------------------------------------------------------------

/// The encrypted file behind a relative attachment src; `None` = an ordinary
/// one, or nothing known about it.
pub(crate) fn info(src: &str) -> Option<Info> {
    FILES.info(src)
}

pub(crate) fn is_gone(src: &str) -> bool {
    id_of(src).as_deref() == Some(GONE_ID)
}

/// [`eui_gpui::host::HostPlugin::media_files`]: what a genUI view reads an
/// encrypted file with.
pub(crate) fn reader(src: &str) -> Option<Arc<dyn eui_gpui::host::AppFiles>> {
    if is_gone(src) {
        return Some(Arc::new(|_: &str| None));
    }
    let info = info(src)?;
    Some(Arc::new(move |_: &str| {
        // Only the listed types are shown in place.
        if info.display == FileDisplay::Download {
            return None;
        }
        let trpc = FILES.read().account.as_ref()?.trpc.clone();
        FILES.open(&trpc, &FILES.get(&info.id)?).map_err(|err| log::warn!("[sealed files] {}: {err}", info.id)).ok()
    }))
}

/// A picture of ours did not load. The id alone may be all this process
/// knows of an encrypted one: its message is asked for, once per key change.
pub(crate) fn look_for(src: &str) {
    let Some(id) = id_of(src).filter(|id| id != GONE_ID) else { return };
    let keys = coding::sealing::changed();
    let trpc = {
        let state = FILES.read();
        let Some(account) = state.account.as_ref() else { return };
        if state.files.contains_key(&id) || state.looked.get(&id) == Some(&keys) {
            return;
        }
        account.trpc.clone()
    };
    FILES.write().looked.insert(id.clone(), keys);
    let looking = std::thread::Builder::new().name("exp-sealed-file".into()).spawn(move || FILES.look_up(&trpc, &id));
    if let Err(err) = looking {
        log::warn!("[sealed files] no lookup: {err}");
    }
}

/// The account's attachment transport: an encrypted file comes out opened,
/// everything else as `inner` fetches it.
pub(crate) fn transport(inner: Arc<dyn AttachmentTransport>, trpc: TrpcClient) -> Arc<dyn AttachmentTransport> {
    Arc::new(Transport { files: &FILES, inner, trpc })
}

struct Transport {
    files: &'static Files,
    inner: Arc<dyn AttachmentTransport>,
    trpc: TrpcClient,
}

/// The server's answer to a plain request for an encrypted file.
const ENCRYPTED_STATUS: u16 = 412;

impl Transport {
    /// The encrypted file behind `url`, or the ordinary one's bytes.
    fn resolve(&self, url: &str) -> anyhow::Result<Result<Held, Vec<u8>>> {
        let src = relative(url, Some(self.trpc.base_url()));
        let Some(id) = id_of(src) else { return self.inner.fetch(url).map(Err) };
        if id == GONE_ID {
            return Err(AttachmentFetchStatus(404).into());
        }
        if let Some(file) = self.files.get(&id) {
            return Ok(Ok(file));
        }
        match self.inner.fetch(url) {
            Ok(bytes) => Ok(Err(bytes)),
            Err(err) if err.downcast_ref() == Some(&AttachmentFetchStatus(ENCRYPTED_STATUS)) => {
                self.files.look_up(&self.trpc, &id).map(Ok).ok_or_else(|| anyhow!(FILES_REFUSED_TEXT))
            }
            Err(err) => Err(err),
        }
    }
}

impl AttachmentTransport for Transport {
    fn fetch(&self, url: &str) -> anyhow::Result<Vec<u8>> {
        match self.resolve(url)? {
            Ok(file) => self.files.open(&self.trpc, &file),
            Err(bytes) => Ok(bytes),
        }
    }

    fn fetch_for_disk(&self, url: &str) -> anyhow::Result<Vec<u8>> {
        self.resolve(url)?.map_or_else(Ok, |_| Err(EncryptedFile.into()))
    }

    fn upload(&self, issue_id: &str, filename: &str, content_type: &str, bytes: &[u8]) -> anyhow::Result<UploadedImage> {
        self.inner.upload(issue_id, filename, content_type, bytes)
    }

    fn upload_session(&self, session_id: &str, filename: &str, content_type: &str, bytes: &[u8]) -> anyhow::Result<UploadedImage> {
        self.inner.upload_session(session_id, filename, content_type, bytes)
    }

    fn upload_team_session_file(&self, team_id: &str, filename: &str, content_type: &str, bytes: &[u8]) -> anyhow::Result<UploadedImage> {
        self.inner.upload_team_session_file(team_id, filename, content_type, bytes)
    }

    fn upload_draft(&self, draft_id: &str, filename: &str, content_type: &str, bytes: &[u8]) -> anyhow::Result<UploadedImage> {
        self.inner.upload_draft(draft_id, filename, content_type, bytes)
    }

    fn upload_as_file(&self, issue_id: &str, filename: &str, content_type: &str, bytes: &[u8]) -> anyhow::Result<UploadedImage> {
        self.inner.upload_as_file(issue_id, filename, content_type, bytes)
    }

    fn upload_draft_as_file(&self, draft_id: &str, filename: &str, content_type: &str, bytes: &[u8]) -> anyhow::Result<UploadedImage> {
        self.inner.upload_draft_as_file(draft_id, filename, content_type, bytes)
    }
}

/// Opens an encrypted file somebody pressed: a picture in the lightbox, a
/// video or audio in the system's player; anything else is saved. `false` =
/// not one of them.
pub(crate) fn open(attachment_id: &str, window: &mut Window, cx: &mut App) -> bool {
    let src = src_of(attachment_id);
    let Some(info) = info(&src) else { return false };
    match info.display {
        FileDisplay::Picture => crate::image_preview::open_image_preview(src, info.name, info.size, None, window, cx),
        FileDisplay::Video | FileDisplay::Audio => crate::media_tile::open_media_in_player(info.id, info.name, window, cx),
        FileDisplay::Download => crate::comment_attachments::save_attachment_as(info.id, info.name, window, cx),
    }
    true
}

/// [`open`] of a pressed attachment link.
pub(crate) fn open_href(src: &str, window: &mut Window, cx: &mut App) -> bool {
    if is_gone(src) {
        crate::toast::show(crate::toast::Toast::error(crate::attachment_markdown_preview::NOT_FOUND_COPY), window, cx);
        return true;
    }
    info(src).is_some_and(|file| open(&file.id, window, cx))
}

/// What the system picks a player by: the type's extension, never the
/// sender's alone.
fn player_name(name: &str, content_type: &str) -> String {
    let extensions: &[&str] = match content_type {
        "video/mp4" => &["mp4", "m4v"],
        "video/quicktime" => &["mov"],
        "video/webm" | "audio/webm" => &["webm"],
        "audio/mpeg" => &["mp3"],
        "audio/mp4" | "audio/x-m4a" => &["m4a"],
        "audio/aac" => &["aac"],
        "audio/ogg" => &["ogg", "oga", "opus"],
        "audio/wav" => &["wav"],
        "audio/flac" => &["flac"],
        _ => &["bin"],
    };
    let has = name.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && extensions.iter().any(|known| ext.eq_ignore_ascii_case(known)));
    if has { name.to_string() } else { format!("{name}.{}", extensions[0]) }
}

/// An encrypted video or audio file as a copy for the system's player, in
/// the account's private folder until the app's next start. Blocking.
pub(crate) fn copy_for_player(attachment_id: &str) -> anyhow::Result<PathBuf> {
    FILES.copy_for_player(attachment_id)
}

impl Files {
    fn copy_for_player(&self, attachment_id: &str) -> anyhow::Result<PathBuf> {
        let (account, held) = {
            let state = self.read();
            state.account.clone().zip(state.files.get(&attachment_id.to_ascii_lowercase()).cloned()).ok_or_else(|| anyhow!(FILES_REFUSED_TEXT))?
        };
        self.or_ask(&account.trpc, &held, |held| self.copy_once(&account, held))
    }

    fn copy_once(&self, account: &Account, held: &Held) -> anyhow::Result<PathBuf> {
        let file = &held.file;
        let (id, entry) = (&file.object.attachment_id, &file.object.entry);
        let still = || if self.dropped(&held.root, held.era) { Err(anyhow!(FILES_REFUSED_TEXT)) } else { Ok(()) };
        let (display, content_type) = file_display(&file.content_type);
        if !matches!(display, FileDisplay::Video | FileDisplay::Audio) {
            return Err(anyhow!(FILES_REFUSED_TEXT));
        }
        let name = player_name(&clean_file_name(&file.name), content_type);
        {
            let open = api::chat_files::opening(&account.data_dir, &account.id)?;
            let path = open.played_dir(id)?.join(&name);
            // It has its name only since its last block verified.
            if std::fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() == entry.size) {
                still()?;
                return Ok(path);
            }
        }
        let download = api::chat_files::download(&account.data_dir, &account.id)?;
        let mut out = OpenOptions::new().write(true).create_new(true).open(download.path())?;
        api::attachments::copy_sealed(&account.trpc, id, sealed_file_bytes(entry.size), &mut out).map_err(|err| fetch_error(err, id))?;
        drop(out);
        // From here on bytes are readable: a sign-out waits for this, or this
        // finds the folder gone.
        let open = api::chat_files::opening(&account.data_dir, &account.id)?;
        let path = open.played_dir(id)?.join(&name);
        still()?;
        enet_core::sealed_file::open_file(entry, &download.path(), &path).map_err(|_| anyhow!(FILES_REFUSED_TEXT))?;
        if let Err(err) = still() {
            let _ = std::fs::remove_file(&path);
            return Err(err);
        }
        Ok(path)
    }
}

/// The line under a message or card whose files do not open.
pub(crate) fn refused_line(cx: &App) -> gpui::AnyElement {
    use gpui::{IntoElement as _, ParentElement as _, Styled as _};
    use gpui_component::ActiveTheme as _;
    gpui::div().text_xs().text_color(cx.theme().muted_foreground).child(FILES_REFUSED_TEXT).into_any_element()
}

/// [`refused_line`] of a synced card, when its files do not open.
pub(crate) fn card_refused_line(message_id: &str, cx: &App) -> Option<gpui::AnyElement> {
    let store = sync::Store::try_global(cx)?;
    let noted = store.collections().messages.read(cx).get(message_id)?.card.as_ref()?.get(CARD_FILES_NOTE).is_some();
    noted.then(|| refused_line(cx))
}

#[cfg(test)]
#[path = "sealed_files_tests.rs"]
mod tests;
