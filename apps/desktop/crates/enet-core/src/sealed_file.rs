//! Sealed chat files (EXP-2969; the spec is
//! `packages/domain-contract/fixtures/sealed-file.json`, its TS reference
//! `packages/domain-contract/src/sealed-file.ts`). The messages and cards
//! that carry the files' keys are [`crate::sealed_message`].
//!
//! ```text
//! sealed = header || block 0 || … || block n-1
//! header = "EXPF" || 0x01 || block size u32 BE (65536) || fileId[16]
//! block  = ChaCha20-Poly1305(key, nonce, aad = header, up to 65536 bytes)
//! nonce  = block number u64 BE || 00 00 00 || 01 on the last block, else 00
//! ```
//!
//! At least one block, so an empty file is one empty last block. Every
//! sealing draws its own key and file id in here; no caller passes one.
//!
//! Files go through in pieces: [`seal_file`] and [`open_file`] from path to
//! path with a few blocks in memory (native), [`FileSealer`] and
//! [`FileOpener`] fed chunk by chunk (what the browser facade uses). An
//! opened file exists only once its last block verified. Available without
//! the `node` feature.

use chacha20poly1305::{aead::AeadInPlace, ChaCha20Poly1305, KeyInit};
use thiserror::Error;

use crate::push::random_bytes;
use crate::sealed::{b64url_decode, b64url_encode};

pub const FILE_MAGIC: [u8; 4] = *b"EXPF";
/// The only file format version this build reads and writes.
pub const FILE_VERSION: u8 = 1;
pub const FILE_HEADER_BYTES: usize = 25;
pub const FILE_BLOCK_BYTES: usize = 65536;
pub const FILE_TAG_BYTES: usize = 16;
/// The largest file that is sealed or opened (its readable size).
pub const MAX_FILE_BYTES: u64 = 52_428_800;

/// Why a file was not sealed or opened. Never holds a key, a name or a path.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum FileError {
    /// Not this format, or a key or file id of the wrong length.
    #[error("not a sealed file")]
    Malformed,
    #[error("a newer sealed file format")]
    Unsupported,
    /// The stored bytes are another file's.
    #[error("the bytes of another file")]
    WrongFile,
    /// Not the length the listed size gives.
    #[error("not the listed length")]
    Length,
    /// A block did not authenticate.
    #[error("the file failed authentication")]
    Refused,
    /// Sealing only: above [`MAX_FILE_BYTES`].
    #[error("the file is too large")]
    TooLarge,
    /// Reading or writing a file failed (the system's own words).
    #[error("file access: {0}")]
    Io(String),
}

impl FileError {
    /// The fixture / TS spelling, plus `tooLarge` and `io`.
    pub fn as_str(&self) -> &'static str {
        match self {
            FileError::Malformed => "malformed",
            FileError::Unsupported => "unsupported",
            FileError::WrongFile => "wrongFile",
            FileError::Length => "length",
            FileError::Refused => "refused",
            FileError::TooLarge => "tooLarge",
            FileError::Io(_) => "io",
        }
    }
}

impl From<std::io::Error> for FileError {
    fn from(e: std::io::Error) -> Self {
        FileError::Io(e.to_string())
    }
}

/// What opens one sealed file: its key, its id and its readable size, as the
/// message lists them (base64url without padding).
#[derive(Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub file_id: String,
    pub key: String,
    pub size: u64,
}

impl std::fmt::Debug for FileEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FileEntry(fileId={}, size={})", self.file_id, self.size)
    }
}

fn block_count(size: u64) -> u64 {
    size.div_ceil(FILE_BLOCK_BYTES as u64).max(1)
}

/// The exact length of a file of `size` bytes once sealed.
pub fn sealed_file_bytes(size: u64) -> u64 {
    (FILE_HEADER_BYTES as u64).saturating_add(size).saturating_add(FILE_TAG_BYTES as u64 * block_count(size))
}

fn header(file_id: &[u8; 16]) -> [u8; FILE_HEADER_BYTES] {
    let mut out = [0u8; FILE_HEADER_BYTES];
    out[..4].copy_from_slice(&FILE_MAGIC);
    out[4] = FILE_VERSION;
    out[5..9].copy_from_slice(&(FILE_BLOCK_BYTES as u32).to_be_bytes());
    out[9..].copy_from_slice(file_id);
    out
}

/// The stored header (or all there is of it) against the listed file id.
fn check_header(stored: &[u8], file_id: &[u8; 16]) -> Result<(), FileError> {
    if stored.len() < 5 || stored[..4] != FILE_MAGIC {
        return Err(FileError::Malformed);
    }
    if stored[4] != FILE_VERSION {
        return Err(FileError::Unsupported);
    }
    if stored.len() < FILE_HEADER_BYTES || stored[5..9] != (FILE_BLOCK_BYTES as u32).to_be_bytes() {
        return Err(FileError::Malformed);
    }
    if stored[9..FILE_HEADER_BYTES] != file_id[..] {
        return Err(FileError::WrongFile);
    }
    Ok(())
}

fn nonce(block: u64, last: bool) -> [u8; 12] {
    let mut out = [0u8; 12];
    out[..8].copy_from_slice(&block.to_be_bytes());
    out[11] = last as u8;
    out
}

// --- sealing -------------------------------------------------------------

/// Seals ONE file, fed in chunks of any size, under a new key and id. The
/// entry (the key) comes out of [`FileSealer::finish`] alone.
pub struct FileSealer {
    cipher: ChaCha20Poly1305,
    key: [u8; 32],
    file_id: [u8; 16],
    header: [u8; FILE_HEADER_BYTES],
    /// The block being filled; sealed once it is known whether it is the last.
    block: Vec<u8>,
    sealed_blocks: u64,
    started: bool,
    size: u64,
}

impl Default for FileSealer {
    fn default() -> Self {
        Self::new()
    }
}

impl FileSealer {
    pub fn new() -> Self {
        Self::with(random_bytes(), random_bytes())
    }

    /// A fixed key and id: test vectors only (a key never seals two contents).
    fn with(key: [u8; 32], file_id: [u8; 16]) -> Self {
        Self {
            cipher: ChaCha20Poly1305::new(&key.into()),
            key,
            file_id,
            header: header(&file_id),
            block: Vec::with_capacity(FILE_BLOCK_BYTES),
            sealed_blocks: 0,
            started: false,
            size: 0,
        }
    }

    /// Takes the next bytes of the file and appends what is sealed so far to
    /// `out`. After `TooLarge` the sealer stays refused.
    pub fn update(&mut self, mut plain: &[u8], out: &mut Vec<u8>) -> Result<(), FileError> {
        self.size = self.size.saturating_add(plain.len() as u64);
        self.check_size()?;
        self.start(out);
        while !plain.is_empty() {
            if self.block.len() == FILE_BLOCK_BYTES {
                self.seal_block(false, out);
            }
            let (now, later) = plain.split_at(plain.len().min(FILE_BLOCK_BYTES - self.block.len()));
            self.block.extend_from_slice(now);
            plain = later;
        }
        Ok(())
    }

    /// Appends the last block and gives what opens the file.
    pub fn finish(mut self, out: &mut Vec<u8>) -> Result<FileEntry, FileError> {
        self.check_size()?;
        self.start(out);
        self.seal_block(true, out);
        Ok(FileEntry { file_id: b64url_encode(&self.file_id), key: b64url_encode(&self.key), size: self.size })
    }

    fn check_size(&self) -> Result<(), FileError> {
        if self.size > MAX_FILE_BYTES {
            return Err(FileError::TooLarge);
        }
        Ok(())
    }

    fn start(&mut self, out: &mut Vec<u8>) {
        if !std::mem::replace(&mut self.started, true) {
            out.extend_from_slice(&self.header);
        }
    }

    fn seal_block(&mut self, last: bool, out: &mut Vec<u8>) {
        let tag = self
            .cipher
            .encrypt_in_place_detached(&nonce(self.sealed_blocks, last).into(), &self.header, &mut self.block)
            .expect("a block is far below the cipher's limit");
        out.extend_from_slice(&self.block);
        out.extend_from_slice(&tag);
        self.block.clear();
        self.sealed_blocks += 1;
    }
}

// --- opening -------------------------------------------------------------

/// Opens ONE stored file, fed in chunks of any size.
///
/// What [`FileOpener::update`] appends is NOT an opened file yet: the caller
/// keeps it to itself (a temporary file in a private folder of the app, a
/// private list) and drops it unless [`FileOpener::finish`] says the whole
/// file verified. An app that abandons a download halfway drops the opener
/// and what it has appended so far.
pub struct FileOpener {
    cipher: ChaCha20Poly1305,
    file_id: [u8; 16],
    size: u64,
    stored_bytes: u64,
    seen: u64,
    header: Vec<u8>,
    block: Vec<u8>,
    opened_blocks: u64,
    failed: Option<FileError>,
}

impl FileOpener {
    /// `stored_bytes` = the length of the stored object, known before its
    /// first byte is read: it is compared before anything is decrypted.
    pub fn new(entry: &FileEntry, stored_bytes: u64) -> Result<Self, FileError> {
        let key: [u8; 32] = b64url_decode(&entry.key).and_then(|b| b.try_into().ok()).ok_or(FileError::Malformed)?;
        let file_id: [u8; 16] = b64url_decode(&entry.file_id).and_then(|b| b.try_into().ok()).ok_or(FileError::Malformed)?;
        Ok(Self {
            cipher: ChaCha20Poly1305::new(&key.into()),
            file_id,
            size: entry.size,
            stored_bytes,
            seen: 0,
            header: Vec::with_capacity(FILE_HEADER_BYTES),
            block: Vec::new(),
            opened_blocks: 0,
            failed: None,
        })
    }

    /// Takes the next stored bytes and appends the blocks they complete to
    /// `out`. A refused opener stays refused.
    pub fn update(&mut self, stored: &[u8], out: &mut Vec<u8>) -> Result<(), FileError> {
        if let Some(failed) = &self.failed {
            return Err(failed.clone());
        }
        let taken = self.take(stored, out);
        self.failed = taken.clone().err();
        taken
    }

    /// `Ok` = every block verified and nothing is missing.
    pub fn finish(self) -> Result<(), FileError> {
        if let Some(failed) = self.failed {
            return Err(failed);
        }
        if self.header.len() < FILE_HEADER_BYTES {
            check_header(&self.header, &self.file_id)?;
            return Err(FileError::Malformed);
        }
        if self.opened_blocks != block_count(self.size) || self.seen != self.stored_bytes {
            return Err(FileError::Length);
        }
        Ok(())
    }

    fn take(&mut self, mut stored: &[u8], out: &mut Vec<u8>) -> Result<(), FileError> {
        self.seen = self.seen.saturating_add(stored.len() as u64);
        if self.header.len() < FILE_HEADER_BYTES {
            let (now, later) = stored.split_at(stored.len().min(FILE_HEADER_BYTES - self.header.len()));
            self.header.extend_from_slice(now);
            stored = later;
            if self.header.len() < FILE_HEADER_BYTES {
                return Ok(());
            }
            check_header(&self.header, &self.file_id)?;
            if self.size > MAX_FILE_BYTES || self.stored_bytes != sealed_file_bytes(self.size) {
                return Err(FileError::Length);
            }
        }
        if self.seen > self.stored_bytes {
            return Err(FileError::Length);
        }
        // The length is exact from here on: the blocks take all of `stored`.
        while !stored.is_empty() {
            let last = self.opened_blocks + 1 == block_count(self.size);
            let plain = if last { (self.size - self.opened_blocks * FILE_BLOCK_BYTES as u64) as usize } else { FILE_BLOCK_BYTES };
            let whole = plain + FILE_TAG_BYTES;
            let (now, later) = stored.split_at(stored.len().min(whole - self.block.len()));
            self.block.reserve_exact(whole - self.block.len());
            self.block.extend_from_slice(now);
            stored = later;
            if self.block.len() < whole {
                break;
            }
            let (body, tag) = self.block.split_at_mut(plain);
            let tag: [u8; FILE_TAG_BYTES] = (&*tag).try_into().expect("the check value's length");
            self.cipher
                .decrypt_in_place_detached(&nonce(self.opened_blocks, last).into(), &self.header, body, &tag.into())
                .map_err(|_| FileError::Refused)?;
            out.extend_from_slice(body);
            self.block.clear();
            self.opened_blocks += 1;
        }
        Ok(())
    }
}

// --- path to path (native) -----------------------------------------------

#[cfg(not(target_family = "wasm"))]
pub use paths::{open_file, seal_file, FILE_PART_SUFFIX};

#[cfg(not(target_family = "wasm"))]
mod paths {
    use std::fs::{self, File, OpenOptions};
    use std::io::{ErrorKind, Read, Write};
    use std::path::{Path, PathBuf};

    use super::*;

    /// The end of the temporary file's name while a file is being written:
    /// `.<random>` + this, in the target's own folder. Only a killed process
    /// leaves one behind: the app deletes those at its start and on sign-out
    /// or account removal, never while a file is being opened or sealed.
    pub const FILE_PART_SUFFIX: &str = ".exp-part";

    /// Seals `source` into `target` under a new key and id. `target` appears
    /// (or is replaced) only when all of it is written; on an error nothing
    /// is left. Blocking: call it off the main thread.
    pub fn seal_file(source: &Path, target: &Path) -> Result<FileEntry, FileError> {
        seal_file_with(FileSealer::new(), source, target)
    }

    pub(super) fn seal_file_with(mut sealer: FileSealer, source: &Path, target: &Path) -> Result<FileEntry, FileError> {
        let mut file = open_source(source, target)?;
        if file.metadata()?.len() > MAX_FILE_BYTES {
            return Err(FileError::TooLarge);
        }
        let mut part = Part::beside(target)?;
        let mut out = Vec::new();
        copy(&mut file, |chunk| {
            sealer.update(chunk, &mut out)?;
            part.write(&mut out)
        })?;
        let entry = sealer.finish(&mut out)?;
        part.write(&mut out)?;
        part.commit(target)?;
        Ok(entry)
    }

    /// Opens the stored file `source` into `target`, readable by this user
    /// alone. `target` appears (or is replaced) only after the last block
    /// verified; on an error nothing is left. Blocking.
    ///
    /// `target` lies in a private folder of the app, never directly in
    /// Downloads or another shared folder: the blocks are written beside it
    /// while they are checked ([`FILE_PART_SUFFIX`]). Saving a file elsewhere
    /// is a copy of the opened one.
    pub fn open_file(entry: &FileEntry, source: &Path, target: &Path) -> Result<(), FileError> {
        let mut file = open_source(source, target)?;
        let mut opener = FileOpener::new(entry, file.metadata()?.len())?;
        let mut part = Part::beside(target)?;
        let mut out = Vec::new();
        copy(&mut file, |chunk| {
            opener.update(chunk, &mut out)?;
            part.write(&mut out)
        })?;
        opener.finish()?;
        part.commit(target)
    }

    fn open_source(source: &Path, target: &Path) -> Result<File, FileError> {
        let file = File::open(source)?;
        // The target replaces what is there: never the source itself.
        if let (Ok(from), Ok(to)) = (fs::canonicalize(source), fs::canonicalize(target)) {
            if from == to {
                return Err(FileError::Io("the target is the source".into()));
            }
        }
        Ok(file)
    }

    fn copy(file: &mut File, mut each: impl FnMut(&[u8]) -> Result<(), FileError>) -> Result<(), FileError> {
        let mut chunk = vec![0u8; FILE_BLOCK_BYTES];
        loop {
            match file.read(&mut chunk) {
                Ok(0) => return Ok(()),
                Ok(n) => each(&chunk[..n])?,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// The file being written; gone again unless committed.
    struct Part {
        path: PathBuf,
        file: Option<File>,
    }

    impl Part {
        fn beside(target: &Path) -> Result<Self, FileError> {
            let name = format!(".{}{FILE_PART_SUFFIX}", data_encoding::HEXLOWER.encode(&random_bytes::<16>()));
            let path = target.with_file_name(name);
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let file = options.open(&path)?;
            Ok(Self { path, file: Some(file) })
        }

        fn write(&mut self, bytes: &mut Vec<u8>) -> Result<(), FileError> {
            self.file.as_mut().expect("open until committed").write_all(bytes)?;
            bytes.clear();
            Ok(())
        }

        fn commit(mut self, target: &Path) -> Result<(), FileError> {
            self.file.as_mut().expect("open until committed").sync_all()?;
            fs::rename(&self.path, target)?;
            self.file = None;
            Ok(())
        }
    }

    impl Drop for Part {
        fn drop(&mut self) {
            if self.file.take().is_some() {
                let _ = fs::remove_file(&self.path);
            }
        }
    }
}

// --- showing an opened file ----------------------------------------------

/// How a file is shown: in place inside an image, video or audio element, or
/// only as a download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileDisplay {
    Picture,
    Video,
    Audio,
    Download,
}

impl FileDisplay {
    pub fn as_str(self) -> &'static str {
        match self {
            FileDisplay::Picture => "picture",
            FileDisplay::Video => "video",
            FileDisplay::Audio => "audio",
            FileDisplay::Download => "download",
        }
    }
}

pub const PICTURE_TYPES: [&str; 5] = ["image/png", "image/jpeg", "image/webp", "image/gif", "image/avif"];
pub const VIDEO_TYPES: [&str; 3] = ["video/mp4", "video/quicktime", "video/webm"];
pub const AUDIO_TYPES: [&str; 8] =
    ["audio/mpeg", "audio/mp4", "audio/x-m4a", "audio/aac", "audio/ogg", "audio/wav", "audio/webm", "audio/flac"];
pub const DOWNLOAD_TYPE: &str = "application/octet-stream";

/// The listed type is the sender's claim: only an exact match is shown in
/// place, under that type; everything else is a download as
/// [`DOWNLOAD_TYPE`].
pub fn file_display(content_type: &str) -> (FileDisplay, &'static str) {
    let lists: [(FileDisplay, &[&'static str]); 3] =
        [(FileDisplay::Picture, &PICTURE_TYPES), (FileDisplay::Video, &VIDEO_TYPES), (FileDisplay::Audio, &AUDIO_TYPES)];
    for (display, types) in lists {
        if let Some(known) = types.iter().find(|known| **known == content_type) {
            return (display, known);
        }
    }
    (FileDisplay::Download, DOWNLOAD_TYPE)
}

pub const FILE_NAME_MAX_BYTES: usize = 200;
pub const FILE_NAME_MAX_EXTENSION_BYTES: usize = 20;
pub const FILE_NAME_FALLBACK: &str = "file";

fn hidden(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// A device name some systems reserve: con, prn, aux, nul, com / lpt + a digit.
fn reserved(stem: &str) -> bool {
    if ["con", "prn", "aux", "nul"].iter().any(|name| stem.eq_ignore_ascii_case(name)) {
        return true;
    }
    let mut chars = stem.chars();
    let port: String = chars.by_ref().take(3).collect();
    ["com", "lpt"].iter().any(|name| port.eq_ignore_ascii_case(name))
        && matches!((chars.next(), chars.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
}

fn trimmed(text: &str) -> &str {
    text.trim_start_matches(' ').trim_end_matches([' ', '.'])
}

/// The first characters of `text` that fit in `max` bytes.
fn cut_bytes(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A sender's file name as it is SHOWN and as a device writes it. Two names
/// can come out the same: every opened copy gets a folder of its own.
pub fn clean_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let readable: String = last
        .chars()
        .filter(|c| !hidden(*c))
        .map(|c| if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let mut clean = trimmed(&readable).to_string();
    if clean.is_empty() {
        return FILE_NAME_FALLBACK.into();
    }
    if reserved(clean.split('.').next().unwrap_or_default().trim_end_matches(' ')) {
        clean.insert(0, '_');
    }
    if clean.len() <= FILE_NAME_MAX_BYTES {
        return clean;
    }
    let extension = match clean.rfind('.') {
        Some(dot) if dot > 0 && clean.len() - dot <= FILE_NAME_MAX_EXTENSION_BYTES => &clean[dot..],
        _ => "",
    };
    let stem = cut_bytes(&clean[..clean.len() - extension.len()], FILE_NAME_MAX_BYTES - extension.len());
    trimmed(&format!("{stem}{extension}")).to_string()
}

#[cfg(test)]
#[path = "sealed_file_tests.rs"]
mod tests;
