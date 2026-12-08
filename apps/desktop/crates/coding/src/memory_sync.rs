//! Team-shared agent memory (part of #EXP-2584; spec:
//! packages/domain-contract/fixtures/agent-memory.json).
//!
//! Agents keep writing their own memory files (`<name>.md` + MEMORY.md in
//! claude's per-project `memory/` dir); the launcher syncs that dir with the
//! team's `agent_memories` rows:
//!
//! - **at launch** ([`write_launch`]): `sessions.brief` `memories` (team-wide
//!   + the run's repository + the member's own) are written as files and
//!   MEMORY.md is rendered from them. A file with unsynced local edits, a
//!   pending deletion and a file the launcher never wrote are left alone;
//!   a file it wrote that no longer comes is removed.
//! - **at every turn end and at exit** ([`turn_ended`], [`run_ended`]): the
//!   dir is diffed against what the launcher last synced (the manifest
//!   beside the dir, shared by every run on that store) and new, changed and
//!   deleted files go up in `memories.upsert`.
//!
//! Files that were in the dir before the launcher first took it over (and
//! not touched since) go up ONCE, at the first sync, in `import` mode
//! ([`import_dir`]: deduplicated by name, the team's copy wins); they stay
//! in the index meanwhile. Everything here is best effort and logged: a failed
//! sync is retried at the next turn end.
//!
//! The pure half ([`render_file`], [`parse_file`], [`render_index`],
//! [`diff_dir`]) replays the fixture; the launch list, the upsert and the
//! archive decisions are the server's (TS reference, same fixture).

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The fixture's `limits`.
pub const NAME_MAX: usize = 64;
pub const DESCRIPTION_MAX: usize = 1024;
pub const BODY_MAX_BYTES: usize = 64 * 1024;
pub const INDEX_MAX_LINES: usize = 200;
pub const UPSERT_MAX_WRITES: usize = 50;

pub const TYPES: [&str; 4] = ["user", "feedback", "project", "reference"];
pub const INDEX_FILE: &str = "MEMORY.md";

/// The manifest beside a memory dir: when the launcher took the dir over
/// and the digest of every file it last synced there.
const MANIFEST_FILE: &str = ".exp-memory-sync.json";
const LOCK_FILE: &str = ".exp-memory-sync.lock";

/// One memory's content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryFile {
    pub name: String,
    pub description: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub body: String,
}

/// Why a file is not a memory (the fixture's refusals).
pub type Refusal = &'static str;

/// `^[a-z0-9][a-z0-9-]*$`, at most [`NAME_MAX`].
pub fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= NAME_MAX
        && chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// One line: every whitespace run holding a line break becomes one space,
/// the ends are trimmed.
pub fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.contains(['\n', '\r']) {
            out.push(' ');
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in text.chars() {
        if c.is_whitespace() {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out.trim().to_string()
}

/// CRLF folded, leading blank lines and trailing whitespace cut.
pub fn normalize_body(body: &str) -> String {
    let lf = body.replace("\r\n", "\n").replace('\r', "\n");
    let mut rest = lf.as_str();
    while let Some(end) = rest.find('\n') {
        if rest[..end].chars().all(|c| c == ' ' || c == '\t') {
            rest = &rest[end + 1..];
        } else {
            break;
        }
    }
    rest.trim_end().to_string()
}

fn quote_scalar(value: &str) -> String {
    let unsafe_start = value
        .chars()
        .next()
        .is_some_and(|c| c.is_whitespace() || "-?:,[]{}#&*!|>'\"%@`".contains(c));
    let plain = !value.is_empty()
        && !unsafe_start
        && !value.contains(": ")
        && !value.contains(" #")
        && !value.chars().last().is_some_and(char::is_whitespace);
    if plain {
        value.to_string()
    } else {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

fn unquote_scalar(raw: &str) -> Option<String> {
    let value = raw.trim();
    if let Some(inner) = value.strip_prefix('"') {
        let inner = inner.strip_suffix('"')?;
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                other => out.push(other),
            }
        }
        return Some(out);
    }
    if let Some(inner) = value.strip_prefix('\'') {
        return Some(inner.strip_suffix('\'')?.replace("''", "'"));
    }
    Some(value.to_string())
}

/// The file the launcher writes for a memory (`<name>.md`).
pub fn render_file(memory: &MemoryFile) -> String {
    format!(
        "---\nname: {}\ndescription: {}\nmetadata:\n  type: {}\n---\n\n{}\n",
        memory.name,
        quote_scalar(&one_line(&memory.description)),
        memory.kind,
        normalize_body(&memory.body),
    )
}

/// A frontmatter line `key: value` → (indented, key, raw value); `None` for
/// any other line.
fn key_line(line: &str) -> Option<(bool, &str, &str)> {
    let indented = line.chars().next().is_some_and(char::is_whitespace);
    let rest = line.trim_start();
    let key_len = rest
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_alphanumeric() || c == '_' || (i > 0 && c == '-')))
        .map_or(rest.len(), |(i, _)| i);
    let key = &rest[..key_len];
    if !key.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') {
        return None;
    }
    let after = rest[key_len..].trim_start().strip_prefix(':')?;
    if after.trim().is_empty() {
        return Some((indented, key, ""));
    }
    if !after.chars().next().is_some_and(char::is_whitespace) {
        return None;
    }
    Some((indented, key, after.trim_start()))
}

/// A memory file back into its content: the STEM is the name, `type` under
/// `metadata:` or at the top level (absent = `project`).
pub fn parse_file(file_name: &str, text: &str) -> Result<MemoryFile, Refusal> {
    let name = match file_name.strip_suffix(".md") {
        Some(name) if file_name != INDEX_FILE => name,
        _ => return Err("file"),
    };
    if !is_name(name) {
        return Err("name");
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.first().map(|l| l.trim()) != Some("---") {
        return Err("frontmatter");
    }
    let close = lines.iter().enumerate().skip(1).find(|(_, l)| l.trim() == "---").map(|(i, _)| i).ok_or("frontmatter")?;
    let mut description: Option<String> = None;
    let mut kind: Option<String> = None;
    let mut in_metadata = false;
    for line in &lines[1..close] {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let Some((indented, key, raw)) = key_line(line) else { continue };
        if !indented {
            in_metadata = key == "metadata" && raw.trim().is_empty();
            if key == "description" {
                description = Some(unquote_scalar(raw).ok_or("frontmatter")?);
            } else if key == "type" {
                kind = unquote_scalar(raw);
            }
        } else if in_metadata && key == "type" {
            kind = unquote_scalar(raw);
        }
    }
    let description = one_line(description.as_deref().unwrap_or(""));
    if description.is_empty() || description.encode_utf16().count() > DESCRIPTION_MAX {
        return Err("description");
    }
    let kind = match kind.as_deref().map(str::trim) {
        None | Some("") => "project".to_string(),
        Some(kind) if TYPES.contains(&kind) => kind.to_string(),
        Some(_) => return Err("type"),
    };
    let body = normalize_body(&lines[close + 1..].join("\n"));
    if body.is_empty() {
        return Err("body");
    }
    if body.len() > BODY_MAX_BYTES {
        return Err("tooLarge");
    }
    Ok(MemoryFile { name: name.to_string(), description, kind, body })
}

/// MEMORY.md: one pointer line per memory in order, at most
/// [`INDEX_MAX_LINES`]; empty for none.
pub fn render_index(memories: &[MemoryFile]) -> String {
    memories
        .iter()
        .take(INDEX_MAX_LINES)
        .map(|m| format!("- [{0}]({0}.md) — {1}\n", m.name, one_line(&m.description)))
        .collect()
}

/// The turn-end diff.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diff {
    pub writes: Vec<MemoryFile>,
    pub archives: Vec<String>,
    pub refused: Vec<(String, Refusal)>,
}

fn is_memory_file(file: &str) -> bool {
    file.ends_with(".md") && file != INDEX_FILE
}

/// `written` = file name → the digest of what the launcher last synced
/// there ([`digest`]); `dir` = file name → its text now.
pub fn diff_dir(written: &BTreeMap<String, String>, dir: &BTreeMap<String, String>) -> Diff {
    let mut diff = Diff::default();
    for (file, text) in dir {
        if !is_memory_file(file) || written.get(file).is_some_and(|d| *d == digest(text)) {
            continue;
        }
        match parse_file(file, text) {
            Ok(memory) => diff.writes.push(memory),
            Err(reason) => diff.refused.push((file.clone(), reason)),
        }
    }
    diff.archives = written
        .keys()
        .filter(|file| is_memory_file(file) && !dir.contains_key(*file))
        .map(|file| file.trim_end_matches(".md").to_string())
        .collect();
    diff
}

pub fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

// ── the dir on disk ─────────────────────────────────────────────────────

#[derive(Debug, Default, Serialize, Deserialize)]
struct Manifest {
    /// When the launcher took the dir over (unix seconds): older untouched
    /// files it never wrote are the import's.
    since: u64,
    /// File name → digest of the text last synced.
    written: BTreeMap<String, String>,
    /// File name → digest of a text the server refused (a `user` memory
    /// from a shared device's host): not offered again until it changes,
    /// never removed.
    #[serde(default)]
    refused: BTreeMap<String, String>,
    /// The one-time import of the files older than the takeover ran.
    #[serde(default)]
    imported: bool,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn manifest_path(dir: &Path) -> PathBuf {
    dir.parent().unwrap_or(dir).join(MANIFEST_FILE)
}

fn load_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_str(&fs::read_to_string(manifest_path(dir)).ok()?).ok()
}

fn save_manifest(dir: &Path, manifest: &Manifest) -> io::Result<()> {
    let path = manifest_path(dir);
    let tmp = path.with_extension(format!("json.{}", std::process::id()));
    fs::write(&tmp, serde_json::to_vec_pretty(manifest).map_err(io::Error::other)?)?;
    fs::rename(tmp, path)
}

/// Runs `f` under the dir's exclusive lock (every run on the store shares
/// it; released when the file drops).
fn locked<T>(dir: &Path, f: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    fs::create_dir_all(dir)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.parent().unwrap_or(dir).join(LOCK_FILE))?;
    lock.lock()?;
    f()
}

struct Entry {
    text: String,
    modified: SystemTime,
}

fn read_dir(dir: &Path) -> BTreeMap<String, Entry> {
    let mut out = BTreeMap::new();
    let Ok(entries) = fs::read_dir(dir) else { return out };
    for entry in entries.flatten() {
        let Some(file) = entry.file_name().to_str().map(str::to_string) else { continue };
        if !is_memory_file(&file) || !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Ok(text) = fs::read_to_string(entry.path()) else { continue };
        let modified = entry.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        out.insert(file, Entry { text, modified });
    }
    out
}

fn write_if_changed(path: &Path, text: &str) -> io::Result<()> {
    if fs::read_to_string(path).is_ok_and(|held| held == text) {
        return Ok(());
    }
    fs::write(path, text)
}

/// Writes a launch's memories into `dir` and renders MEMORY.md; answers
/// the index it wrote. Never overwrites a file with unsynced edits, never
/// brings back a pending deletion, never touches a file it did not write.
pub fn write_launch(dir: &Path, memories: &[MemoryFile]) -> io::Result<String> {
    locked(dir, || {
        let mut manifest = load_manifest(dir).unwrap_or(Manifest { since: now_secs(), ..Manifest::default() });
        let held = read_dir(dir);
        let mut launched = Vec::new();
        for memory in memories.iter().filter(|m| is_name(&m.name)) {
            let file = format!("{}.md", memory.name);
            let text = render_file(memory);
            let synced = manifest.written.get(&file).cloned();
            match (held.get(&file), synced) {
                // Unsynced local edits win until they are uploaded.
                (Some(local), Some(d)) if digest(&local.text) != d => {}
                // A file the launcher never wrote: adopted only when equal.
                (Some(local), None) => {
                    if local.text == text {
                        manifest.written.insert(file.clone(), digest(&text));
                    }
                }
                // A pending deletion stays deleted.
                (None, Some(_)) => continue,
                _ => {
                    fs::write(dir.join(&file), &text)?;
                    manifest.written.insert(file.clone(), digest(&text));
                }
            }
            launched.push(file);
        }
        // Files it wrote that no longer come (archived, or over the budget).
        let gone: Vec<String> =
            manifest.written.keys().filter(|file| !launched.contains(file)).cloned().collect();
        for file in gone {
            match held.get(&file) {
                Some(local) if digest(&local.text) == manifest.written[&file] => {
                    fs::remove_file(dir.join(&file))?;
                    manifest.written.remove(&file);
                }
                _ => {}
            }
        }
        // The index: the launch list, then every other memory file here
        // (newest first), as it reads now.
        let now = read_dir(dir);
        let mut index: Vec<MemoryFile> = launched
            .iter()
            .filter_map(|file| now.get(file).and_then(|e| parse_file(file, &e.text).ok()))
            .collect();
        let mut rest: Vec<(&String, &Entry)> = now.iter().filter(|(file, _)| !launched.contains(file)).collect();
        rest.sort_by(|a, b| b.1.modified.cmp(&a.1.modified).then(a.0.cmp(b.0)));
        index.extend(rest.into_iter().filter_map(|(file, e)| parse_file(file, &e.text).ok()));
        let text = render_index(&index);
        write_if_changed(&dir.join(INDEX_FILE), &text)?;
        save_manifest(dir, &manifest)?;
        Ok(text)
    })
}

/// The files a sync looks at: those it wrote, and those changed since it
/// took the dir over (older untouched ones are the import's).
fn candidates(dir: &Path, manifest: &Manifest) -> BTreeMap<String, Entry> {
    let since = SystemTime::UNIX_EPOCH + Duration::from_secs(manifest.since);
    read_dir(dir)
        .into_iter()
        .filter(|(file, e)| manifest.written.contains_key(file) || e.modified >= since)
        .collect()
}

fn iso(time: SystemTime) -> String {
    chrono::DateTime::<chrono::Utc>::from(time).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Uploads what changed in `dir` since the launcher last synced it. A dir
/// it never took over is left alone. Answers the number of entries sent.
pub fn sync_dir(trpc: &api::TrpcClient, session_id: &str, dir: &Path) -> io::Result<usize> {
    locked(dir, || {
        let Some(mut manifest) = load_manifest(dir) else { return Ok(0) };
        let mut sent = 0;
        if !manifest.imported {
            sent += import_dir(trpc, session_id, dir, &mut manifest)?;
            manifest.imported = true;
            save_manifest(dir, &manifest)?;
        }
        let held = candidates(dir, &manifest);
        let texts: BTreeMap<String, String> = held
            .iter()
            .filter(|(f, e)| manifest.refused.get(*f).is_none_or(|d| *d != digest(&e.text)))
            .map(|(f, e)| (f.clone(), e.text.clone()))
            .collect();
        let diff = diff_dir(&manifest.written, &texts);
        for (file, reason) in &diff.refused {
            log::info!("memory: {} is not a memory ({reason}), not synced", dir.join(file).display());
        }
        let writes: Vec<api::session_device::MemoryWrite> = diff
            .writes
            .iter()
            .map(|m| api::session_device::MemoryWrite {
                name: m.name.clone(),
                description: m.description.clone(),
                kind: m.kind.clone(),
                body: m.body.clone(),
                written_at: iso(held[&format!("{}.md", m.name)].modified),
            })
            .collect();
        let archives: Vec<api::session_device::MemoryArchive> = diff
            .archives
            .iter()
            .map(|name| api::session_device::MemoryArchive { name: name.clone(), written_at: iso(SystemTime::now()) })
            .collect();
        sent += send_writes(trpc, session_id, "sync", dir, &mut manifest, &writes, &texts)?;
        for chunk in archives.chunks(UPSERT_MAX_WRITES) {
            api::session_device::memories_upsert(trpc, session_id, "sync", &[], chunk).map_err(io::Error::other)?;
            for archive in chunk {
                manifest.written.remove(&format!("{}.md", archive.name));
            }
            sent += chunk.len();
            save_manifest(dir, &manifest)?;
        }
        Ok(sent)
    })
}

/// The ONE-TIME import of the device's existing store: every memory file
/// older than the takeover that the launcher never wrote goes up in `import`
/// mode (a name the team already has is skipped: the server's copy replaces
/// the file at the next launch). A file that is not a memory stays as it is.
fn import_dir(trpc: &api::TrpcClient, session_id: &str, dir: &Path, manifest: &mut Manifest) -> io::Result<usize> {
    let since = SystemTime::UNIX_EPOCH + Duration::from_secs(manifest.since);
    let mut writes = Vec::new();
    let mut texts = BTreeMap::new();
    for (file, entry) in read_dir(dir) {
        if manifest.written.contains_key(&file) || entry.modified >= since {
            continue;
        }
        match parse_file(&file, &entry.text) {
            Ok(m) => writes.push(api::session_device::MemoryWrite {
                name: m.name,
                description: m.description,
                kind: m.kind,
                body: m.body,
                written_at: iso(entry.modified),
            }),
            Err(reason) => {
                log::info!("memory: {} is not a memory ({reason}), not imported", dir.join(&file).display());
                continue;
            }
        }
        texts.insert(file, entry.text);
    }
    send_writes(trpc, session_id, "import", dir, manifest, &writes, &texts)
}

/// Sends `writes` in chunks; each one the server took (any outcome but
/// `refused`: a `user` memory from a shared device's host) is recorded as
/// synced, so a stale one is replaced by the server's at the next launch.
/// A refused file stays the device's own: noted apart (not offered again
/// while unchanged), never recorded as synced, so never removed.
fn send_writes(
    trpc: &api::TrpcClient,
    session_id: &str,
    mode: &str,
    dir: &Path,
    manifest: &mut Manifest,
    writes: &[api::session_device::MemoryWrite],
    texts: &BTreeMap<String, String>,
) -> io::Result<usize> {
    let mut sent = 0;
    for chunk in writes.chunks(UPSERT_MAX_WRITES) {
        let results =
            api::session_device::memories_upsert(trpc, session_id, mode, chunk, &[]).map_err(io::Error::other)?;
        for (write, result) in chunk.iter().zip(results.iter()) {
            let file = format!("{}.md", write.name);
            let sent = digest(&texts[&file]);
            if result.outcome == "refused" {
                manifest.refused.insert(file, sent);
                continue;
            }
            manifest.refused.remove(&file);
            manifest.written.insert(file, sent);
        }
        sent += chunk.len();
        save_manifest(dir, manifest)?;
    }
    Ok(sent)
}

// ── the runs that sync ──────────────────────────────────────────────────

fn runs() -> &'static Mutex<HashMap<String, PathBuf>> {
    static RUNS: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
    RUNS.get_or_init(Mutex::default)
}

/// The run syncs `dir` from now on (its launch wrote it).
pub fn register(session_id: &str, dir: PathBuf) {
    runs().lock().unwrap_or_else(|p| p.into_inner()).insert(session_id.to_string(), dir);
}

fn dir_of(session_id: &str) -> Option<PathBuf> {
    runs().lock().unwrap_or_else(|p| p.into_inner()).get(session_id).cloned()
}

fn sync_in_background(trpc: Arc<api::TrpcClient>, session_id: String, dir: PathBuf) {
    let spawned = std::thread::Builder::new().name("memory-sync".into()).spawn(move || {
        match sync_dir(&trpc, &session_id, &dir) {
            Ok(0) => {}
            Ok(sent) => log::info!("memory: synced {sent} change(s) of {} for {session_id}", dir.display()),
            Err(err) => log::warn!("memory: sync of {} for {session_id} failed, retried next turn: {err}", dir.display()),
        }
    });
    if let Err(err) = spawned {
        log::warn!("memory: no sync thread: {err}");
    }
}

/// A turn of the run ended: its dir's changes go up.
pub fn turn_ended(trpc: &Arc<api::TrpcClient>, session_id: &str) {
    if let Some(dir) = dir_of(session_id) {
        sync_in_background(Arc::clone(trpc), session_id.to_string(), dir);
    }
}

/// The run exited: a last sync, and it stops syncing.
pub fn run_ended(trpc: &Arc<api::TrpcClient>, session_id: &str) {
    let dir = runs().lock().unwrap_or_else(|p| p.into_inner()).remove(session_id);
    if let Some(dir) = dir {
        sync_in_background(Arc::clone(trpc), session_id.to_string(), dir);
    }
}

#[cfg(test)]
#[path = "memory_sync_tests.rs"]
mod tests;
