//! `exp://<team>/<repo>`: eCode's own git through an Exponential server
//! (#EXP-1616). The team bucket IS the remote: the server holds the refs (a
//! compare-and-swap row each) and hands out presigned URLs; packs move
//! straight between this device and the bucket. No git process runs on the
//! server.
//!
//! - fetch = download every live pack newer than this repo's cursor and
//!   `git index-pack` it (a repack makes one newer pack holding what it
//!   replaced, so the cursor stays valid). #EXP-2836: the cursor lives in the
//!   COMMON git dir (every linked worktree shares it and the object store),
//!   each pack's `.keep` only lasts until the fetched refs are written
//!   ([`Kept`]), and the downloaded pack has no name on disk while git reads
//!   it, so a killed fetch leaves nothing behind;
//! - push = `git pack-objects` of what the remote lacks (never thin), one
//!   presigned PUT, then ONE request moving every ref by CAS. A non-forced
//!   update must be a fast-forward of the remote ref (checked here, the
//!   server cannot run git); a ref that moved meanwhile is rejected whole.
//!
//! The wire is `/api/ecode/git/<op>` with a repo token as the bearer
//! (`repositories.credentials`, or a device job's token).

use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::http::{client, net_error, send, transfer_client, with_json};
use crate::{Error, GitCommand, Result};

/// The refs the server holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteRefs {
    /// The default branch as a full ref (`refs/heads/main`).
    pub head: Option<String>,
    /// Full ref name → sha.
    pub refs: BTreeMap<String, String>,
}

/// One update `git push` asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefPush {
    /// The local commit (`None` = delete the remote ref).
    pub src: Option<String>,
    /// The full remote ref.
    pub dst: String,
    pub force: bool,
}

/// A live pack of the remote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemotePack {
    pub id: String,
    pub seq: u64,
    pub bytes: u64,
    pub url: String,
}

/// Where devices push their snapshots of uncommitted work (auto_push.rs).
const SNAPSHOT_REFS: &str = "refs/exp-wip/";

/// The largest object the server takes (`MAX_UPLOAD_BYTES`, git-routes.ts).
pub const MAX_UPLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// The client of one repo on one server.
pub struct ExpGit {
    api: reqwest::blocking::Client,
    transfer: reqwest::blocking::Client,
    base: String,
    token: String,
}

/// The pack header's object count (`PACK`, version, count).
fn pack_objects_in(path: &Path) -> Result<u32> {
    let mut header = [0u8; 12];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut header))
        .map_err(|e| Error::git("read pack", e))?;
    if &header[..4] != b"PACK" {
        return Err(Error::git("read pack", "not a pack"));
    }
    Ok(u32::from_be_bytes([header[8], header[9], header[10], header[11]]))
}

static SCRATCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A scratch file path (removed by the caller).
pub(crate) fn scratch(name: &str) -> PathBuf {
    let n = SCRATCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("ecode-{}-{n}-{name}", std::process::id()))
}

/// #EXP-2198: a bucket transfer that failed in transit (a dropped
/// connection: `Http { status: 0 }`) or on the store's side (5xx) is tried
/// again, 3 tries in all; one blip on a presigned URL used to fail the whole
/// CI run or train. Anything else (a 4xx, a local file error) fails at once.
fn with_transfer_retry<T>(mut attempt: impl FnMut() -> Result<T>) -> Result<T> {
    with_transfer_retry_after(&TRANSFER_RETRY_DELAYS, &mut attempt)
}

const TRANSFER_RETRY_DELAYS: [std::time::Duration; 2] = [std::time::Duration::from_millis(500), std::time::Duration::from_secs(2)];

fn with_transfer_retry_after<T>(delays: &[std::time::Duration], attempt: &mut impl FnMut() -> Result<T>) -> Result<T> {
    let mut waits = delays.iter();
    loop {
        match attempt() {
            Err(Error::Http { status, detail }) if status == 0 || status >= 500 => match waits.next() {
                Some(wait) => std::thread::sleep(*wait),
                None => return Err(Error::Http { status, detail }),
            },
            other => return other,
        }
    }
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The common git dir of `git_dir` (a linked worktree's names it in
/// `commondir`).
pub fn common_dir(git_dir: &Path) -> PathBuf {
    match std::fs::read_to_string(git_dir.join("commondir")) {
        Ok(common) => {
            let common = Path::new(common.trim_end_matches(['\n', '\r']));
            if common.is_absolute() {
                common.to_path_buf()
            } else {
                git_dir.join(common)
            }
        }
        Err(_) => git_dir.to_path_buf(),
    }
}

/// #EXP-2836: the `.keep`s of the packs a fetch indexed. A keep guards a
/// pack whose objects no ref reaches yet against a concurrent repack; once
/// the caller wrote the fetched refs (or gave up) it is only dead weight: a
/// kept pack is never consolidated by `git gc`, and every fetch used to leave
/// one forever (26 GB of them on one machine). Dropping this removes them.
#[must_use = "the packs stay kept until this drops: hold it until the refs are written"]
#[derive(Debug, Default)]
pub struct Kept(Vec<PathBuf>);

impl Kept {
    /// Takes over `other`'s keeps.
    pub fn absorb(&mut self, mut other: Kept) {
        self.0.append(&mut other.0);
    }

    /// The keep files held.
    pub fn paths(&self) -> &[PathBuf] {
        &self.0
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        for keep in self.0.drain(..) {
            let _ = std::fs::remove_file(keep);
        }
    }
}

/// A scratch file open for reading and writing whose name is already gone
/// (unix: the open handle keeps the bytes until it closes, so neither an
/// error nor a kill leaves the file behind). Elsewhere the name goes when
/// the returned guard drops.
fn anonymous_file(name: &str) -> Result<(std::fs::File, Option<Scratch>)> {
    let path = scratch(name);
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| Error::git("write pack", e))?;
    let guard = Scratch(path);
    if cfg!(unix) {
        drop(guard);
        return Ok((file, None));
    }
    Ok((file, Some(guard)))
}

impl ExpGit {
    /// `server` = the instance (`https://app.exponential.at`), `token` = a
    /// repo token (`expg_…`).
    pub fn new(server: &str, token: impl Into<String>) -> Result<Self> {
        let transfer = transfer_client("git-remote-exp")?;
        Ok(Self { api: client("git-remote-exp")?, transfer, base: server.trim_end_matches('/').to_string(), token: token.into() })
    }

    fn url(&self, op: &str) -> String {
        format!("{}/api/ecode/git/{op}", self.base)
    }

    fn get(&self, op: &str) -> Result<Value> {
        let request = self.api.get(self.url(op)).bearer_auth(&self.token);
        send(request, &[&self.token])?.ok(&[&self.token])
    }

    fn post(&self, op: &str, body: &Value) -> Result<crate::http::Response> {
        send(with_json(self.api.post(self.url(op)).bearer_auth(&self.token), body), &[&self.token])
    }

    /// The remote's refs.
    pub fn refs(&self) -> Result<RemoteRefs> {
        let body = self.get("refs")?;
        let refs = body["refs"]
            .as_object()
            .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
            .unwrap_or_default();
        Ok(RemoteRefs { head: body["head"].as_str().map(str::to_string), refs })
    }

    /// The live packs newer than `after` (oldest first).
    pub fn packs(&self, after: u64) -> Result<Vec<RemotePack>> {
        let body = self.get(&format!("packs?after={after}"))?;
        Ok(body["packs"]
            .as_array()
            .map(|packs| {
                packs
                    .iter()
                    .filter_map(|p| {
                        Some(RemotePack {
                            id: p["id"].as_str()?.to_string(),
                            seq: p["seq"].as_u64()?,
                            bytes: p["bytes"].as_u64().unwrap_or(0),
                            url: p["url"].as_str()?.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Downloads a presigned URL into `path`.
    pub fn download(&self, url: &str, path: &Path) -> Result<()> {
        let mut file = std::fs::File::create(path).map_err(|e| Error::git("write pack", e))?;
        self.download_into(url, &mut file)
    }

    /// Downloads a presigned URL into `file` (from its start; a retry
    /// starts over), leaving it positioned at its start.
    fn download_into(&self, url: &str, file: &mut std::fs::File) -> Result<()> {
        let local = |e: std::io::Error| Error::git("write pack", e);
        with_transfer_retry(|| {
            let mut response = self.transfer.get(url).send().map_err(net_error)?;
            if !response.status().is_success() {
                return Err(Error::Http { status: response.status().as_u16(), detail: "download from the bucket failed".into() });
            }
            file.set_len(0).map_err(local)?;
            file.rewind().map_err(local)?;
            response.copy_to(file).map_err(net_error)?;
            Ok(())
        })?;
        file.rewind().map_err(local)
    }

    /// Downloads one remote pack and indexes it into `git_dir`'s objects
    /// with a `.keep` (`pack_dir` = where it lands), added to `kept`. A keep
    /// that was there before this fetch (the same pack indexed earlier) is
    /// left alone.
    fn index_pack(&self, git_dir: &Path, pack_dir: &Path, pack: &RemotePack, kept: &mut Kept) -> Result<()> {
        let started = std::time::SystemTime::now() - std::time::Duration::from_secs(2);
        let (mut file, _name) = anonymous_file("fetch.pack")?;
        self.download_into(&pack.url, &mut file)?;
        let out = git_at(git_dir).args(["index-pack", "--stdin", "--keep=ecode"]).run_stdin(file)?;
        if let Some(hash) = out.lines().find_map(|line| line.strip_prefix("keep\t")) {
            let keep = pack_dir.join(format!("pack-{}.keep", hash.trim()));
            let ours = std::fs::metadata(&keep).and_then(|m| m.modified()).is_ok_and(|at| at >= started);
            if ours {
                kept.0.push(keep);
            }
        }
        Ok(())
    }

    /// Where `git_dir`'s packs live (its common objects dir, or
    /// `GIT_OBJECT_DIRECTORY`).
    fn pack_dir(git_dir: &Path) -> Result<PathBuf> {
        let path = git_at(git_dir).args(["rev-parse", "--git-path", "objects/pack"]).run()?;
        Ok(PathBuf::from(path.trim()))
    }

    /// Uploads `path` as a new `kind` (`pack` | `bundle`) object; its key.
    pub fn upload(&self, kind: &str, path: &Path) -> Result<String> {
        let bytes = std::fs::metadata(path).map_err(|e| Error::git("read upload", e))?.len();
        let grant = self.post("upload", &json!({ "kind": kind, "bytes": bytes }))?.ok(&[&self.token])?;
        let (Some(key), Some(url)) = (grant["key"].as_str(), grant["url"].as_str()) else {
            return Err(Error::Http { status: 200, detail: "upload: no key".into() });
        };
        with_transfer_retry(|| {
            let file = std::fs::File::open(path).map_err(|e| Error::git("read upload", e))?;
            let response = self
                .transfer
                .put(url)
                .header("content-type", "application/octet-stream")
                .header("content-length", bytes)
                .body(reqwest::blocking::Body::sized(file, bytes))
                .send()
                .map_err(net_error)?;
            if !response.status().is_success() {
                return Err(Error::Http { status: response.status().as_u16(), detail: "upload to the bucket failed".into() });
            }
            Ok(())
        })?;
        Ok(key.to_string())
    }

    /// The cursor file of `git_dir` for this server and repository (the
    /// newest pack seq it holds). #EXP-2626: keyed on the token's
    /// REPOSITORY, never the token itself: every job (and every credentials
    /// call) mints a new token, so a token-keyed cursor started at 0 each
    /// time and re-downloaded and re-indexed every pack of the repo.
    /// #EXP-2836: in the COMMON git dir: the objects are shared by every
    /// linked worktree, and a cursor per worktree made each new worktree's
    /// first fetch download the whole repository again.
    fn cursor_path(&self, git_dir: &Path) -> PathBuf {
        self.cursor_in(&common_dir(git_dir))
    }

    fn cursor_in(&self, dir: &Path) -> PathBuf {
        let repo = token_repository(&self.token).unwrap_or_default();
        let tag = crate::content_id(format!("{}|{repo}", self.base).as_bytes());
        dir.join("ecode").join(format!("exp-{}.cursor", &tag[..16]))
    }

    /// The cursor; a worktree's own one from before #EXP-2836 counts too.
    fn read_cursor(&self, git_dir: &Path) -> u64 {
        let read = |path: PathBuf| std::fs::read_to_string(path).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        read(self.cursor_path(git_dir)).max(read(self.cursor_in(git_dir)))
    }

    fn write_cursor(&self, git_dir: &Path, seq: u64) -> Result<()> {
        let path = self.cursor_path(git_dir);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Error::git("write cursor", e))?;
        }
        std::fs::write(path, seq.to_string()).map_err(|e| Error::git("write cursor", e))
    }

    /// Brings every remote object newer than the cursor into the repository
    /// at `git_dir`; the packs indexed stay kept until the answer drops.
    pub fn fetch(&self, git_dir: &Path) -> Result<Kept> {
        let mut kept = Kept::default();
        let packs = self.packs(self.read_cursor(git_dir))?;
        if packs.is_empty() {
            return Ok(kept);
        }
        let pack_dir = Self::pack_dir(git_dir)?;
        for pack in &packs {
            self.index_pack(git_dir, &pack_dir, pack, &mut kept)?;
            self.write_cursor(git_dir, pack.seq)?;
        }
        Ok(kept)
    }

    /// #EXP-2176: moves the cursor past every live pack without downloading
    /// them (the repository already holds their objects: an import pushed
    /// them from here). A pack it lacks is still read by `fetch_wanted`.
    pub fn skip_fetched(&self, git_dir: &Path) -> Result<()> {
        match self.packs(self.read_cursor(git_dir))?.last() {
            Some(pack) => self.write_cursor(git_dir, pack.seq),
            None => Ok(()),
        }
    }

    /// Fetches until every sha in `wanted` is here with everything it
    /// reaches; hold the answer until the refs naming them are written
    /// ([`Kept`]). A pruned or lost local copy re-reads the live packs before
    /// the cursor, newest first, only until nothing is missing (#EXP-2836:
    /// not every pack, the repo's whole base pack included). The commit alone
    /// is not enough: a snapshot's pack leaves out the files the one before
    /// it had, and this repository may have pruned those since.
    pub fn fetch_wanted(&self, git_dir: &Path, wanted: &[&str]) -> Result<Kept> {
        // From 0 the fetch reads every pack there is.
        let all_read = self.read_cursor(git_dir) == 0;
        let mut kept = self.fetch(git_dir)?;
        let mut missing = missing_objects(git_dir, wanted)?;
        if missing.is_empty() && (all_read || reaches_all(git_dir, wanted)?) {
            return Ok(kept);
        }
        let packs = self.packs(0)?;
        // A gap no pack fills is looked for once per new pack, not per fetch.
        let gap = common_dir(git_dir).join("ecode").join("gap");
        let newest = packs.last().map(|p| p.seq.to_string()).unwrap_or_default();
        if missing.is_empty() && std::fs::read_to_string(&gap).is_ok_and(|seq| seq == newest) {
            return Ok(kept);
        }
        let pack_dir = Self::pack_dir(git_dir)?;
        for pack in packs.iter().rev() {
            self.index_pack(git_dir, &pack_dir, pack, &mut kept)?;
            let still: Vec<&str> = missing.iter().map(String::as_str).collect();
            missing = missing_objects(git_dir, &still)?;
            if missing.is_empty() && reaches_all(git_dir, wanted)? {
                return Ok(kept);
            }
        }
        if let Some(sha) = missing.first() {
            return Err(Error::git("fetch", format!("the remote does not hold {sha}")));
        }
        // Every pack read and still a gap: git says which object it misses.
        let _ = std::fs::write(&gap, newest);
        Ok(kept)
    }

    /// Builds a pack of `tips` minus everything the remote's `refs` reach
    /// (when here); `None` = nothing to send.
    ///
    /// `snapshots` = the push moves only snapshots (`refs/exp-wip/*`), from
    /// these commits. A snapshot is a sibling of the one before and `^commit`
    /// leaves out only the files of commits `tips` descend from, so the trees
    /// of the replaced ones are left out too, or every file would go up again.
    /// The pack is then complete only together with older snapshots', and a
    /// reader keeps only what its own refs reach (git prunes the rest after
    /// two weeks) without ever downloading a pack twice. So every other push
    /// (`None`) relies on no snapshot ref at all, not even on one that already
    /// holds the very commit it pushes.
    fn pack_for(&self, git_dir: &Path, tips: &[String], remote: &RemoteRefs, snapshots: Option<&[String]>) -> Result<Option<Scratch>> {
        if tips.is_empty() {
            return Ok(None);
        }
        let input = Scratch(scratch("revs"));
        let mut lines: Vec<String> = tips.to_vec();
        let mut held: Vec<String> = remote
            .refs
            .iter()
            .filter(|(name, _)| snapshots.is_some() || !name.starts_with(SNAPSHOT_REFS))
            .map(|(_, sha)| sha.clone())
            .collect();
        held.extend(snapshots.unwrap_or_default().iter().map(|sha| format!("{sha}^{{tree}}")));
        held.sort_unstable();
        held.dedup();
        let names: Vec<&str> = held.iter().map(String::as_str).collect();
        let missing: std::collections::HashSet<String> = missing_objects(git_dir, &names)?.into_iter().collect();
        lines.extend(held.iter().filter(|name| !missing.contains(*name)).map(|name| format!("^{name}")));
        std::fs::write(&input.0, lines.join("\n") + "\n").map_err(|e| Error::git("pack-objects", e))?;
        // Without bitmaps (`gc` writes one in a bare repository): with one,
        // git also leaves out files only other branches hold.
        let pack = Scratch(scratch("push.pack"));
        git_at(git_dir).args(["pack-objects", "--stdout", "--revs", "--quiet", "--no-use-bitmap-index"]).run_files(Some(&input.0), Some(&pack.0))?;
        Ok(if pack_objects_in(&pack.0)? == 0 { None } else { Some(pack) })
    }

    /// Uploads the objects of `tips` the remote lacks, moving no ref (a
    /// device job's squash or rebase commit). The pack's key, if any.
    pub fn send_objects(&self, git_dir: &Path, tips: &[String]) -> Result<Option<String>> {
        let remote = self.refs()?;
        let Some(pack) = self.pack_for(git_dir, tips, &remote, None)? else { return Ok(None) };
        let key = self.upload("pack", &pack.0)?;
        let answer = self.post("push", &json!({ "pack": key, "updates": [] }))?;
        answer.ok(&[&self.token])?;
        Ok(Some(key))
    }

    /// `git push`: per update, `Ok` or the reason it was refused. All
    /// accepted updates move together (one CAS); a moved remote ref fails
    /// them all with "fetch first".
    pub fn push(&self, git_dir: &Path, updates: &[RefPush]) -> Result<Vec<(String, std::result::Result<(), String>)>> {
        let remote = self.refs()?;
        let mut outcome = Vec::new();
        let mut accepted = Vec::new();
        for update in updates {
            let old = remote.refs.get(&update.dst).cloned();
            let refused = match (&update.src, &old) {
                (None, None) => Some("the remote ref does not exist".to_string()),
                (Some(new), Some(old)) if !update.force && new != old => {
                    if !has_object(git_dir, old) {
                        Some("fetch first".to_string())
                    } else if !is_ancestor(git_dir, old, new) {
                        Some("non-fast-forward".to_string())
                    } else {
                        None
                    }
                }
                _ => None,
            };
            match refused {
                Some(why) => outcome.push((update.dst.clone(), Err(why))),
                None => {
                    if update.src.as_deref() != old.as_deref() {
                        accepted.push(json!({ "ref": update.dst, "old": old, "new": update.src }));
                    }
                    outcome.push((update.dst.clone(), Ok(())));
                }
            }
        }
        if accepted.is_empty() {
            return Ok(outcome);
        }
        let tips: Vec<String> = accepted.iter().filter_map(|u| u["new"].as_str().map(str::to_string)).collect();
        let only_snapshots = accepted.iter().all(|u| u["ref"].as_str().is_some_and(|name| name.starts_with(SNAPSHOT_REFS)));
        let replaced: Vec<String> = accepted.iter().filter_map(|u| u["old"].as_str().map(str::to_string)).collect();
        let pack = self.pack_for(git_dir, &tips, &remote, only_snapshots.then_some(&replaced[..]))?;
        let key = match &pack {
            Some(pack) => Some(self.upload("pack", &pack.0)?),
            None => None,
        };
        let answer = self.post("push", &json!({ "pack": key, "updates": accepted }))?;
        if answer.status == 409 {
            let moved = answer.body["rejected"].as_str().unwrap_or_default().to_string();
            for (dst, result) in &mut outcome {
                if result.is_ok() {
                    *result = Err(if *dst == moved { "fetch first".to_string() } else { "atomic push failed".to_string() });
                }
            }
            return Ok(outcome);
        }
        answer.ok(&[&self.token])?;
        Ok(outcome)
    }

    /// The presigned GET of one of the repo's objects (device jobs).
    pub fn object_url(&self, key: &str) -> Result<String> {
        let mut query = String::new();
        for byte in key.bytes() {
            if byte.is_ascii_alphanumeric() || b"-_./".contains(&byte) {
                query.push(byte as char);
            } else {
                query.push_str(&format!("%{byte:02X}"));
            }
        }
        let body = self.get(&format!("object?key={query}"))?;
        body["url"].as_str().map(str::to_string).ok_or_else(|| Error::Http { status: 200, detail: "object: no url".into() })
    }

    /// Records an uploaded bundle as a backup (device jobs).
    pub fn record_bundle(&self, key: &str, refs: &BTreeMap<String, String>) -> Result<()> {
        self.post("bundle", &json!({ "key": key, "refs": refs }))?.ok(&[&self.token]).map(|_| ())
    }

    /// One pack replaces `replaces` (device jobs).
    pub fn record_repack(&self, key: &str, replaces: &[String]) -> Result<()> {
        self.post("repack", &json!({ "pack": key, "replaces": replaces }))?.ok(&[&self.token]).map(|_| ())
    }

    /// One pack and `refs` replace every pack and ref (device jobs).
    pub fn record_restore(&self, key: &str, refs: &BTreeMap<String, String>) -> Result<()> {
        self.post("restore", &json!({ "pack": key, "refs": refs }))?.ok(&[&self.token]).map(|_| ())
    }
}

/// A git command on the repository at `git_dir`.
pub(crate) fn git_at(git_dir: &Path) -> GitCommand {
    GitCommand::new(None).arg(format!("--git-dir={}", git_dir.display()))
}

/// Whether `sha` is in the repository.
pub(crate) fn has_object(git_dir: &Path, sha: &str) -> bool {
    git_at(git_dir).args(["cat-file", "-e", &format!("{sha}^{{object}}")]).run().is_ok()
}

/// #EXP-2626: the shas of `wanted` the repository lacks, in ONE
/// `cat-file --batch-check` (a process per sha took seconds on a repo of
/// 1600 refs, before every job).
pub(crate) fn missing_objects(git_dir: &Path, wanted: &[&str]) -> Result<Vec<String>> {
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let input = Scratch(scratch("batch-check.in"));
    let output = Scratch(scratch("batch-check.out"));
    std::fs::write(&input.0, wanted.join("\n") + "\n").map_err(|e| Error::git("cat-file", e))?;
    git_at(git_dir).args(["cat-file", "--batch-check=%(objectname)"]).run_files(Some(&input.0), Some(&output.0))?;
    let out = std::fs::read_to_string(&output.0).map_err(|e| Error::git("cat-file", e))?;
    Ok(out.lines().filter_map(|line| line.strip_suffix(" missing")).map(str::to_string).collect())
}

/// Whether everything the commits `wanted` reach is here, apart from what
/// the repository's own refs reach (a gap behind one of those is not seen).
fn reaches_all(git_dir: &Path, wanted: &[&str]) -> Result<bool> {
    if wanted.is_empty() {
        return Ok(true);
    }
    let refs = git_at(git_dir).args(["for-each-ref", "--format=%(objectname)"]).run()?;
    let refs: Vec<&str> = refs.lines().collect();
    let gone = missing_objects(git_dir, &refs)?;
    let mut lines: Vec<String> = wanted.iter().map(|sha| sha.to_string()).collect();
    lines.extend(refs.iter().filter(|sha| !gone.iter().any(|g| g == *sha)).map(|sha| format!("^{sha}")));
    let input = Scratch(scratch("reaches"));
    std::fs::write(&input.0, lines.join("\n") + "\n").map_err(|e| Error::git("rev-list", e))?;
    Ok(git_at(git_dir).args(["rev-list", "--objects", "--quiet", "--stdin"]).run_files(Some(&input.0), None).is_ok())
}

/// The repository a repo token names (`expg_<base64url JSON {r, …}>.<mac>`).
fn token_repository(token: &str) -> Option<String> {
    let body = token.strip_prefix("expg_")?.split('.').next()?;
    let payload: Value = serde_json::from_slice(&base64url_decode(body)?).ok()?;
    payload["r"].as_str().map(str::to_string)
}

fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes().filter(|c| *c != b'=') {
        acc = (acc << 6) | value(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn is_ancestor(git_dir: &Path, ancestor: &str, of: &str) -> bool {
    git_at(git_dir).args(["merge-base", "--is-ancestor", ancestor, of]).run().is_ok()
}

/// Refs a job keeps in its cache that the remote never holds (an import's
/// copy of the other remote, `exp_jobs::IMPORTED`).
const LOCAL_ONLY: &[&str] = &["refs/import/"];

/// Makes the repository's refs equal `refs` (a job's cache mirrors the
/// remote). #EXP-2626: only the refs that differ are written (a steady cache
/// writes nothing), and `LOCAL_ONLY` refs stay (a quick job's sync runs
/// beside an import).
pub(crate) fn mirror_refs(git_dir: &Path, refs: &BTreeMap<String, String>) -> Result<()> {
    let existing = git_at(git_dir).args(["for-each-ref", "--format=%(refname) %(objectname)"]).run()?;
    let existing: BTreeMap<&str, &str> = existing.lines().filter_map(|line| line.split_once(' ')).collect();
    let mut script = String::new();
    for name in existing.keys().filter(|n| !refs.contains_key(**n) && !LOCAL_ONLY.iter().any(|p| n.starts_with(p))) {
        script.push_str(&format!("delete {name}\n"));
    }
    for (name, sha) in refs.iter().filter(|(name, sha)| existing.get(name.as_str()) != Some(&sha.as_str())) {
        script.push_str(&format!("update {name} {sha}\n"));
    }
    if script.is_empty() {
        return Ok(());
    }
    let input = Scratch(scratch("update-ref"));
    std::fs::write(&input.0, script).map_err(|e| Error::git("update-ref", e))?;
    git_at(git_dir).args(["update-ref", "--stdin"]).run_files(Some(&input.0), None)
}

#[cfg(test)]
mod transfer_retry_tests {
    use super::*;

    #[test]
    fn a_dropped_transfer_is_tried_again_but_a_refusal_is_not() {
        let delays = [std::time::Duration::ZERO; 2];
        let mut calls = 0;
        let ok = with_transfer_retry_after(&delays, &mut || {
            calls += 1;
            if calls < 3 { Err(Error::Http { status: 0, detail: "reset".into() }) } else { Ok(calls) }
        });
        assert_eq!(ok.unwrap(), 3);
        let mut calls = 0;
        let gone = with_transfer_retry_after(&delays, &mut || -> Result<()> {
            calls += 1;
            Err(Error::Http { status: 503, detail: "slow down".into() })
        });
        assert!(matches!(gone, Err(Error::Http { status: 503, .. })) && calls == 3, "{calls}");
        let mut calls = 0;
        let refused = with_transfer_retry_after(&delays, &mut || -> Result<()> {
            calls += 1;
            Err(Error::Http { status: 403, detail: "expired".into() })
        });
        assert!(matches!(refused, Err(Error::Http { status: 403, .. })) && calls == 1);
    }
}

#[cfg(test)]
mod cache_sync_tests {
    use super::*;

    fn token(payload: &str) -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let bytes = payload.as_bytes();
        let mut body = String::new();
        for chunk in bytes.chunks(3) {
            let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (*b as u32) << (16 - 8 * i));
            for i in 0..=chunk.len() {
                body.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            }
        }
        format!("expg_{body}.mac")
    }

    /// #EXP-2626: every job carries a fresh token (its expiry differs); the
    /// cursor must not, or each job re-reads every pack of the repo.
    #[test]
    fn the_pack_cursor_outlives_the_token() {
        let dir = std::env::temp_dir();
        let a = ExpGit::new("https://x.test", token(r#"{"r":"repo-1","u":"u","s":"job","exp":1}"#)).unwrap();
        let b = ExpGit::new("https://x.test", token(r#"{"r":"repo-1","u":"u","s":"job","exp":22}"#)).unwrap();
        let other = ExpGit::new("https://x.test", token(r#"{"r":"repo-2","u":"u","s":"job","exp":1}"#)).unwrap();
        assert_eq!(token_repository(&a.token).as_deref(), Some("repo-1"));
        assert_eq!(a.cursor_path(&dir), b.cursor_path(&dir));
        assert_ne!(a.cursor_path(&dir), other.cursor_path(&dir));
    }

    /// #EXP-2836: the downloaded pack has no name while it is read, so a
    /// killed fetch cannot leave an `ecode-<pid>-<n>-fetch.pack` behind.
    #[cfg(unix)]
    #[test]
    fn a_fetched_pack_has_no_name_on_disk() {
        use std::io::Write;
        let (mut file, guard) = anonymous_file("fetch.pack").unwrap();
        assert!(guard.is_none());
        file.write_all(b"PACK").unwrap();
        file.rewind().unwrap();
        let prefix = format!("ecode-{}-", std::process::id());
        let named: Vec<_> = std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with(&prefix) && n.ends_with("-fetch.pack"))
            .collect();
        assert!(named.is_empty(), "{named:?}");
        let mut back = String::new();
        file.read_to_string(&mut back).unwrap();
        assert_eq!(back, "PACK");
    }

    #[test]
    fn missing_objects_and_ref_sync_take_one_pass() {
        let dir = scratch("sync-test.git");
        let git = |args: &[&str]| git_at(&dir).args(args.iter().copied()).run().unwrap().trim().to_string();
        crate::LocalRepo::init_bare(&dir).unwrap();
        let tree = git(&["mktree"]);
        let commit = git_at(&dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "commit-tree", &tree, "-m", "one"])
            .run()
            .unwrap()
            .trim()
            .to_string();
        let absent = "1111111111111111111111111111111111111111";
        assert_eq!(missing_objects(&dir, &[&commit, absent]).unwrap(), vec![absent.to_string()]);
        git(&["update-ref", "refs/import/heads/x", &commit]);
        git(&["update-ref", "refs/heads/gone", &commit]);
        let refs: BTreeMap<String, String> = [("refs/heads/main".to_string(), commit.clone())].into();
        mirror_refs(&dir, &refs).unwrap();
        // A second sync of equal refs writes nothing (and does not fail).
        mirror_refs(&dir, &refs).unwrap();
        let listed = git(&["for-each-ref", "--format=%(refname)"]);
        assert_eq!(listed.lines().collect::<Vec<_>>(), ["refs/heads/main", "refs/import/heads/x"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
