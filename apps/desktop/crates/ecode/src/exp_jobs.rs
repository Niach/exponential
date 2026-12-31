//! The git jobs a team device runs for eCode's own forge (#EXP-1616): the
//! server queues a `device_commands` row of kind `ecode_job`, the daemon
//! hands its `args` here with a cache directory, and completes the row with
//! the JSON this returns (`{ok: true, result}` or `{ok: false, reason,
//! message}`). A job only WRITES OBJECTS (a squash, merge or rebase commit goes up
//! as a pack, a backup as a bundle); every ref move stays the server's CAS.
//!
//! The cache is a bare repository per repo, filled from the bucket by
//! [`ExpGit::fetch`] and its refs mirrored from the server before each job.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{json, Value};

use crate::exp_git::{git_at, mirror_refs, scratch, ExpGit, RefPush};
use crate::{Credentials, Error, GitRemote, Identity, LocalRepo, Remote, Result};

/// The committer of the commits a job makes (squash, rebase).
fn job_identity() -> Identity {
    Identity { name: "Exponential".into(), email: "noreply@exponential.at".into() }
}

/// Opens (or creates) the job cache at `cache` and brings it up to the
/// remote: every object, and refs equal to the server's. #EXP-2626: a quick
/// job (a read) and a long one (a mirror push, a backup) run side by side on
/// one cache (the runner's lanes), so the sync itself holds an exclusive
/// file lock beside the cache; it is incremental (the pack cursor), so a
/// read waits for seconds at most, never for the long job.
pub fn sync_cache(git: &ExpGit, cache: &Path) -> Result<(LocalRepo, BTreeMap<String, String>)> {
    let _held = sync_lock(cache)?;
    if !cache.join("HEAD").exists() {
        // #EXP-1617: gix's bare init creates only the last directory (the
        // lock above made the parent: a fresh data dir's first job failed).
        LocalRepo::init_bare(cache)?;
    }
    let refs = git.refs()?;
    let wanted: Vec<&str> = refs.refs.values().map(String::as_str).collect();
    // #EXP-2836: the fetched packs stay kept only until the refs name them.
    let kept = git.fetch_wanted(cache, &wanted)?;
    mirror_refs(cache, &refs.refs)?;
    drop(kept);
    // #FEED-424: opened after the fetch: a store is sized for the packs it
    // finds when it opens.
    let repo = LocalRepo::open(cache)?;
    Ok((repo.with_identity(job_identity()), refs.refs))
}

/// The exclusive lock of `cache`'s sync (`<cache>.lock`, released on drop).
fn sync_lock(cache: &Path) -> Result<std::fs::File> {
    let invalid = |e: std::io::Error| crate::Error::Invalid(format!("job cache lock: {e}"));
    if let Some(parent) = cache.parent() {
        std::fs::create_dir_all(parent).map_err(invalid)?;
    }
    let mut name = cache.as_os_str().to_owned();
    name.push(".lock");
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(std::path::PathBuf::from(name)).map_err(invalid)?;
    file.lock().map_err(invalid)?;
    Ok(file)
}

/// `Name <email>` → an identity; `None` when it is not that shape.
pub fn parse_author(line: &str) -> Option<Identity> {
    let (name, rest) = line.trim().rsplit_once('<')?;
    let email = rest.strip_suffix('>')?.trim();
    let name = name.trim();
    (!name.is_empty() && email.contains('@')).then(|| Identity { name: name.to_string(), email: email.to_string() })
}

fn arg<'a>(args: &'a Value, name: &str) -> Result<&'a str> {
    args[name].as_str().ok_or_else(|| Error::Invalid(format!("the job has no `{name}`")))
}

/// `git diff --numstat` of `from..to`: path → (additions, deletions).
fn numstat(cache: &Path, from: Option<&str>, to: &str) -> BTreeMap<String, (u64, u64)> {
    let empty_tree = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    let out = git_at(cache).args(["diff", "--numstat", "--no-renames", from.unwrap_or(empty_tree), to]).run().unwrap_or_default();
    out.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let (a, d, path) = (parts.next()?, parts.next()?, parts.next()?);
            Some((path.to_string(), (a.parse().unwrap_or(0), d.parse().unwrap_or(0))))
        })
        .collect()
}

/// One job. `cache` = this repo's bare cache directory.
pub fn run_job(git: &ExpGit, cache: &Path, args: &Value) -> Result<Value> {
    let op = arg(args, "op")?;
    let (repo, refs) = sync_cache(git, cache)?;
    match op {
        "mergeability" => {
            let (check, _) = repo.mergeability(arg(args, "base")?, arg(args, "head")?)?;
            Ok(serde_json::to_value(check).unwrap_or(Value::Null))
        }
        "squash" | "merge" => {
            // #EXP-1617: the PR's author (`Name <email>`, merge-train.json
            // `units[].prs[].author`); the job's identity when unknown.
            let author = args.get("author").and_then(Value::as_str).and_then(parse_author);
            let (base, head, message) = (arg(args, "base")?, arg(args, "head")?, arg(args, "message")?);
            // #FEED-318: `merge` = a merge commit (the repo's rule for this base).
            let sha = match op {
                "merge" => repo.merge_commit_by(base, head, message, author.as_ref())?,
                _ => repo.squash_commit_by(base, head, message, author.as_ref())?,
            };
            git.send_objects(cache, std::slice::from_ref(&sha))?;
            Ok(json!({ "sha": sha }))
        }
        "rebase_onto" => {
            let sha = repo.rebase_commits(arg(args, "tip")?, arg(args, "onto")?, arg(args, "upstream")?)?;
            git.send_objects(cache, std::slice::from_ref(&sha))?;
            Ok(json!({ "sha": sha }))
        }
        "files" => {
            let (base, head) = (arg(args, "base")?, arg(args, "head")?);
            let origin = repo.merge_base(base, head)?;
            let stats = numstat(cache, origin.as_deref(), head);
            let files: Vec<Value> = repo
                .diff(origin.as_deref(), head)?
                .into_iter()
                .map(|file| {
                    let (additions, deletions) = stats.get(&file.path).copied().unwrap_or((0, 0));
                    json!({ "path": file.path, "previousPath": null, "change": file.change, "additions": additions, "deletions": deletions, "patch": null })
                })
                .collect();
            Ok(json!({ "files": files }))
        }
        "is_ancestor" => Ok(json!({ "yes": repo.is_ancestor(arg(args, "ancestor")?, arg(args, "of")?)? })),
        // #FEED-412: the nearest of many (the server infers a PR's base from
        // every open PR): one job, where a probe each queued one by one.
        "nearest_ancestor" => {
            let of = arg(args, "of")?;
            let mut best: Option<&str> = None;
            for sha in args["candidates"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                if repo.is_ancestor(sha, of)? && best.map_or(Ok(true), |best| repo.is_ancestor(best, sha))? {
                    best = Some(sha);
                }
            }
            Ok(json!({ "sha": best }))
        }
        // #EXP-1617: a file at a commit (our CI reads `.exponential/ci.json`
        // to plan a run). `null` = no such file; non-UTF-8 bytes are replaced.
        "read_file" => {
            let bytes = repo.read_file(arg(args, "sha")?, arg(args, "path")?)?;
            Ok(json!({ "text": bytes.map(|b| String::from_utf8_lossy(&b).into_owned()) }))
        }
        // #EXP-1617: the files directly in a directory at a commit (our CI
        // lists `.github/workflows`). `null` = no such directory.
        "list_dir" => {
            let dir = arg(args, "path")?.trim_end_matches('/').to_string();
            let prefix = format!("{dir}/");
            let tree = repo.tree(Some(arg(args, "sha")?))?;
            let files: Vec<&str> = tree
                .keys()
                .filter_map(|path| path.strip_prefix(&prefix))
                .filter(|rest| !rest.is_empty() && !rest.contains('/'))
                .collect();
            let any = tree.keys().any(|path| path.starts_with(&prefix));
            Ok(if any { json!({ "files": files }) } else { json!({ "files": null }) })
        }
        // #EXP-1617: the merge train's batch, composed like the GitHub train
        // (feature `compose`, `crate::compose`): answers the outcome + the
        // dispatch list; the head's objects go to the bucket, no ref moves.
        #[cfg(feature = "compose")]
        "compose" => compose(git, cache, args),
        "backup" => backup(git, cache, &repo, &refs),
        "restore" => restore(git, arg(args, "bundle")?),
        "repack" => repack(git),
        "mirror" => mirror(&repo, &refs, args),
        "push_train" => push_train(&repo, &refs, args),
        "import" => import(git, cache, &refs, args),
        other => Err(Error::Invalid(format!("unknown eCode job `{other}`"))),
    }
}

/// `compose` {train_id, base_sha, mode, units, workflows?}: the batch
/// composed in a THROWAWAY worktree of the cache (removed after), the repo's
/// commands run there. `workflows` = the server's CI for the train when the
/// base's `.exponential/merge-train.json` names none (`ci` absent): our
/// pipeline file with an `on.merge_train` trigger. A compose that fails
/// answers an outcome with its `error` (the TS engine's cli.ts), never a
/// failed job.
#[cfg(feature = "compose")]
fn compose(git: &ExpGit, cache: &Path, args: &Value) -> Result<Value> {
    use crate::compose::{compose, error_outcome, read_config, ComposeInput};
    let train_id = arg(args, "train_id")?.to_string();
    let base_sha = arg(args, "base_sha")?.to_string();
    let mode = serde_json::from_value(args.get("mode").cloned().unwrap_or_else(|| json!("test")))
        .map_err(|e| Error::Invalid(format!("the job's `mode`: {e}")))?;
    // `units` as the list or as its JSON text (the dispatch inputs' form).
    let units = match &args["units"] {
        Value::String(text) => serde_json::from_str(text),
        other => serde_json::from_value(other.clone()),
    }
    .map_err(|e| Error::Invalid(format!("the job's `units`: {e}")))?;
    let identity = job_identity();
    let workflows: Vec<String> = args["workflows"].as_array().map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let mut input = ComposeInput { train_id, base_sha, mode, units, config: None, identity: Some((identity.name, identity.email)) };
    let dir = scratch("compose");
    let dir_arg = dir.display().to_string();
    git_at(cache).args(["worktree", "add", "--detach", "--quiet", &dir_arg, &input.base_sha]).run()?;
    let composed = read_config(&dir, &input.base_sha).and_then(|mut config| {
        if config.ci.is_none() && !workflows.is_empty() {
            config.ci = Some(ecode_core::TrainCi { workflows });
        }
        input.config = Some(config);
        compose(&dir, &input)
    });
    let _ = git_at(cache).args(["worktree", "remove", "--force", &dir_arg]).run();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = git_at(cache).args(["worktree", "prune"]).run();
    let (outcome, dispatch) = match composed {
        Ok(result) => {
            if let Some(head) = &result.outcome.head {
                git.send_objects(cache, std::slice::from_ref(head))?;
            }
            (result.outcome, result.dispatch)
        }
        Err(error) => (error_outcome(&input.train_id, &input.base_sha, &error.to_string()), vec![]),
    };
    Ok(json!({ "outcome": outcome, "dispatch": dispatch }))
}

/// A bundle snapshot of every ref into the bucket.
fn backup(git: &ExpGit, cache: &Path, repo: &LocalRepo, refs: &BTreeMap<String, String>) -> Result<Value> {
    if refs.is_empty() {
        return Ok(json!({ "skipped": "empty repository" }));
    }
    let path = scratch("backup.bundle");
    let names: Vec<&str> = refs.keys().map(String::as_str).collect();
    let created = repo.bundle_create(&path, &names, &[]);
    let result = created.and_then(|info| {
        let key = git.upload("bundle", &path)?;
        let held: BTreeMap<String, String> = info.refs.into_iter().collect();
        git.record_bundle(&key, &held)?;
        Ok(json!({ "key": key, "refs": held.len() }))
    });
    let _ = std::fs::remove_file(&path);
    let _ = cache;
    result
}

/// A backup becomes the repo again: its objects as ONE pack, its refs as
/// every ref (the server swaps both in one transaction).
fn restore(git: &ExpGit, bundle_key: &str) -> Result<Value> {
    let bundle = scratch("restore.bundle");
    let fresh = scratch("restore.git");
    let pack = scratch("restore.pack");
    let result = (|| {
        git.download(&git.object_url(bundle_key)?, &bundle)?;
        let repo = LocalRepo::init_bare(&fresh)?;
        let info = repo.bundle_verify(&bundle)?;
        if !info.prerequisites.is_empty() {
            return Err(Error::Invalid("the backup is not a full bundle".into()));
        }
        repo.git().args(["fetch", "--quiet", "--no-tags"]).arg(bundle.as_os_str()).arg("+refs/*:refs/*").run()?;
        let refs: BTreeMap<String, String> = info.refs.into_iter().filter(|(name, _)| name.starts_with("refs/")).collect();
        git_at(&fresh).args(["pack-objects", "--all", "--stdout", "--quiet"]).run_files(None, Some(&pack))?;
        let key = git.upload("pack", &pack)?;
        git.record_restore(&key, &refs)?;
        Ok(json!({ "key": key, "refs": refs.len() }))
    })();
    let _ = std::fs::remove_file(&bundle);
    let _ = std::fs::remove_file(&pack);
    let _ = std::fs::remove_dir_all(&fresh);
    result
}

/// #EXP-2836: which live packs a repack rolls into one, as indices into
/// `bytes`: geometric, like `git repack --geometric=2`. Every pack left alone
/// is at least twice the size of everything smaller together; the largest
/// pack that is not goes into the roll with all the smaller ones (stopping at
/// the first gap instead left a row of equal big packs behind a few small
/// ones forever). So the repo's base pack is rewritten only once the packs on
/// top of it reach half its size, and the one new pack a fetch downloads
/// after a repack holds about what was pushed since, not the whole
/// repository each time (every 48 pushes). Empty = nothing to repack.
pub fn repack_set(bytes: &[u64]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..bytes.len()).collect();
    order.sort_by_key(|&i| bytes[i]);
    let mut smaller = 0u64;
    let mut taken = 0;
    for (n, &i) in order.iter().enumerate() {
        if n > 0 && bytes[i] < smaller.saturating_mul(2) {
            taken = n + 1;
        }
        smaller = smaller.saturating_add(bytes[i]);
    }
    let mut set = order[..taken].to_vec();
    set.sort_unstable();
    set
}

/// The smaller roll when [`repack_set`]'s does not fit into one upload: only
/// the smallest packs, up to the first one at least twice their sum.
fn repack_small_set(bytes: &[u64]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..bytes.len()).collect();
    order.sort_by_key(|&i| bytes[i]);
    let mut sum = 0u64;
    let mut taken = 0;
    for &i in &order {
        if taken > 0 && bytes[i] >= sum.saturating_mul(2) {
            break;
        }
        sum = sum.saturating_add(bytes[i]);
        taken += 1;
    }
    if taken < 2 {
        return Vec::new();
    }
    let mut set = order[..taken].to_vec();
    set.sort_unstable();
    set
}

/// The rolls to try, in order, while the pack of the one before was too big
/// to upload: [`repack_set`], [`repack_small_set`], and the smallest packs
/// that fit into one upload even with nothing in common, so a repository
/// with something to roll always gets fewer packs. One that reads more than
/// four uploads' worth is left out (a job has minutes, not hours).
fn repack_rolls(bytes: &[u64], max_upload: u64) -> Vec<Vec<usize>> {
    let sum = |set: &[usize]| set.iter().fold(0u64, |sum, &i| sum.saturating_add(bytes[i]));
    let full = repack_set(bytes);
    if full.is_empty() {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..bytes.len()).collect();
    order.sort_by_key(|&i| bytes[i]);
    while sum(&order) > max_upload {
        order.pop();
    }
    order.sort_unstable();
    let mut rolls: Vec<Vec<usize>> = Vec::new();
    for roll in [full, repack_small_set(bytes), order] {
        if roll.len() >= 2 && sum(&roll) <= max_upload.saturating_mul(4) && !rolls.contains(&roll) {
            rolls.push(roll);
        }
    }
    rolls
}

/// Live packs become one (every object kept, reachable or not: a squash
/// commit uploaded a moment before its ref moves must survive); which ones:
/// [`repack_set`]. A roll whose pack is too big to upload falls back to a
/// smaller one: refused, it would leave every pack where it was and be
/// queued again by the next push.
fn repack(git: &ExpGit) -> Result<Value> {
    repack_within(git, crate::exp_git::MAX_UPLOAD_BYTES)
}

/// [`repack`] with the upload limit as an argument (the tests').
#[doc(hidden)]
pub fn repack_within(git: &ExpGit, max_upload: u64) -> Result<Value> {
    let mut too_big = false;
    for attempt in 0.. {
        // Asked again each time: the download links last minutes.
        let live = git.packs(0)?;
        let sizes: Vec<u64> = live.iter().map(|p| p.bytes).collect();
        let Some(roll) = repack_rolls(&sizes, max_upload).into_iter().nth(attempt) else { break };
        let packs: Vec<_> = roll.into_iter().map(|i| live[i].clone()).collect();
        let fresh = scratch("repack.git");
        let list = scratch("repack.objects");
        let pack = scratch("repack.pack");
        let result = (|| -> Result<Option<Value>> {
            LocalRepo::init_bare(&fresh)?;
            for remote in &packs {
                let file = scratch("repack-in.pack");
                let downloaded = git.download(&remote.url, &file);
                let indexed = downloaded.and_then(|()| git_at(&fresh).args(["index-pack", "--stdin"]).run_files(Some(&file), None));
                let _ = std::fs::remove_file(&file);
                indexed?;
            }
            git_at(&fresh)
                .args(["cat-file", "--batch-all-objects", "--batch-check=%(objectname)"])
                .run_files(None, Some(&list))?;
            git_at(&fresh).args(["pack-objects", "--stdout", "--quiet"]).run_files(Some(&list), Some(&pack))?;
            if std::fs::metadata(&pack).map_err(|e| Error::git("read pack", e))?.len() > max_upload {
                return Ok(None);
            }
            let key = git.upload("pack", &pack)?;
            let replaces: Vec<String> = packs.iter().map(|p| p.id.clone()).collect();
            git.record_repack(&key, &replaces)?;
            Ok(Some(json!({ "key": key, "replaced": replaces.len() })))
        })();
        for path in [&list, &pack] {
            let _ = std::fs::remove_file(path);
        }
        let _ = std::fs::remove_dir_all(&fresh);
        match result? {
            Some(done) => return Ok(done),
            None => too_big = true,
        }
    }
    Ok(json!({ "skipped": if too_big { "too big for one upload" } else { "nothing to repack" } }))
}

/// Every branch and tag to the mirror, forced and pruned: the mirror equals
/// the bucket (a branch deleted here, a merged head included, goes there).
/// #EXP-2176: the merge train's `exp-train/*` stay here, #EXP-2833: so do
/// the devices' `exp/leftover-*` (`MIRROR_EXCLUDED`); an EMPTY repository
/// pushes nothing (a prune would wipe the other side).
fn mirror(repo: &LocalRepo, refs: &BTreeMap<String, String>, args: &Value) -> Result<Value> {
    let pushed = refs.keys().filter(|name| branch_or_tag(name) && !matches_any(name, crate::MIRROR_EXCLUDED)).count();
    if pushed == 0 {
        return Ok(json!({ "pushed": 0, "skipped": "empty repository" }));
    }
    // #EXP-2534: `prune` false = the remote keeps its own branches.
    sync_remote(args)?.push_mirror(&repo.git_dir(), args["prune"].as_bool().unwrap_or(true))?;
    Ok(json!({ "pushed": pushed }))
}

/// #EXP-2534 `push_train` {url, username?, token?, branch, sha}: the merge
/// train's ref (`exp-train/<id>`, which the mirror never carries) forced to
/// the mirror's remote, so the repo's CI there runs on the composed batch.
/// Only a train ref, and only at the sha the server holds it at.
fn push_train(repo: &LocalRepo, refs: &BTreeMap<String, String>, args: &Value) -> Result<Value> {
    let branch = arg(args, "branch")?;
    let sha = arg(args, "sha")?;
    let name = format!("refs/heads/{branch}");
    if !matches_any(&name, &[crate::TRAIN_REFS]) || branch.contains("..") {
        return Err(Error::Invalid(format!("`{branch}` is not a merge train ref")));
    }
    if refs.get(&name).map(String::as_str) != Some(sha) {
        return Err(Error::Invalid(format!("{branch} is not at {sha}")));
    }
    sync_remote(args)?.push(&repo.git_dir(), &[crate::PushSpec::branch(sha, branch, true)])?;
    Ok(json!({ "pushed": branch, "sha": sha }))
}

/// Whether `name` matches one of the `refs/…*` prefix patterns.
fn matches_any(name: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|pattern| name.starts_with(pattern.trim_end_matches('*')))
}

fn branch_or_tag(name: &str) -> bool {
    name.starts_with("refs/heads/") || name.starts_with("refs/tags/")
}

/// A branch or tag an import carries (and that makes a repository non-empty):
/// all but the merge train's.
fn imported_ref(name: &str) -> bool {
    branch_or_tag(name) && !matches_any(name, &[crate::TRAIN_REFS])
}

/// The job's other side: its url with the job's credentials, or anonymous.
fn sync_remote(args: &Value) -> Result<GitRemote<Credentials>> {
    let url = arg(args, "url")?;
    // #EXP-2863: the other side of a sync is an https URL, nothing else
    // (the integration tests' builds: or an absolute local path).
    let https = url.get(..8).is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"));
    if !https && !(cfg!(feature = "local-sync") && url.starts_with('/')) {
        return Err(Error::Invalid("a sync's remote is an https URL".into()));
    }
    match (args["username"].as_str(), args["token"].as_str()) {
        (Some(username), Some(token)) => GitRemote::new(Credentials::new(url, username, token, None)?),
        _ => Ok(GitRemote::anonymous(url)),
    }
}

/// The server refuses one upload past 2 GB (`MAX_UPLOAD_BYTES`); an import
/// keeps each pack well under it.
pub const IMPORT_STEP_BYTES: u64 = 1536 * 1024 * 1024;
/// Ref updates per push (the server takes at most 500).
const IMPORT_BATCH: usize = 200;
const IMPORTED: &str = "refs/import/";

/// #EXP-2176: Import once. The other remote's branches and tags come into
/// the job cache (under `refs/import/`), then go into this EMPTY repository:
/// the default branch first, stepped along its first-parent history when
/// the objects pass `step_bytes` so no one pack passes the upload cap, then
/// the other refs in batches (each pack holds only what the earlier pushes
/// lack). Answers `{head, refs, steps}`; the server makes `head` the
/// repository's default branch.
fn import(git: &ExpGit, cache: &Path, refs: &BTreeMap<String, String>, args: &Value) -> Result<Value> {
    import_with(git, cache, refs, args, IMPORT_STEP_BYTES)
}

pub fn import_with(git: &ExpGit, cache: &Path, refs: &BTreeMap<String, String>, args: &Value, step_bytes: u64) -> Result<Value> {
    if refs.keys().any(|name| imported_ref(name)) {
        return Err(Error::Invalid("only an empty repository can import".into()));
    }
    let remote = sync_remote(args)?;
    let remote_head = remote.head_branch(cache).ok().flatten();
    let mut specs = vec![format!("+refs/heads/*:{IMPORTED}heads/*"), format!("+refs/tags/*:{IMPORTED}tags/*")];
    specs.push(format!("^{}", crate::TRAIN_REFS));
    let spec_refs: Vec<&str> = specs.iter().map(String::as_str).collect();
    let result = (|| {
        remote.fetch(cache, &spec_refs)?;
        let listed = git_at(cache).args(["for-each-ref", "--format=%(refname) %(objectname)", IMPORTED]).run()?;
        let imported: BTreeMap<String, String> = listed
            .lines()
            .filter_map(|line| {
                let (name, sha) = line.split_once(' ')?;
                Some((format!("refs/{}", name.strip_prefix(IMPORTED)?), sha.to_string()))
            })
            .filter(|(name, _)| imported_ref(name))
            .collect();
        if imported.is_empty() {
            return Ok(json!({ "head": Value::Null, "refs": 0, "steps": 0 }));
        }
        let head = remote_head
            .filter(|branch| imported.contains_key(&format!("refs/heads/{branch}")))
            .or_else(|| ["main", "master"].into_iter().find(|b| imported.contains_key(&format!("refs/heads/{b}"))).map(str::to_string))
            .or_else(|| imported.keys().find_map(|name| name.strip_prefix("refs/heads/").map(str::to_string)));
        let push = |updates: Vec<RefPush>| -> Result<()> {
            for (dst, outcome) in git.push(cache, &updates)? {
                if let Err(why) = outcome {
                    return Err(Error::Invalid(format!("importing {dst}: {why}")));
                }
            }
            Ok(())
        };
        let mut steps = 0;
        let mut rest: Vec<(String, String)> = imported.clone().into_iter().collect();
        if let Some(branch) = &head {
            let dst = format!("refs/heads/{branch}");
            let tip = imported[&dst].clone();
            let parts = pack_bytes(cache).div_ceil(step_bytes.max(1)).max(1) as usize;
            let line = if parts > 1 { first_parents(cache, &tip)? } else { Vec::new() };
            for k in 1..parts.min(line.len().max(1)) {
                let sha = line[(line.len() * k / parts).saturating_sub(1)].clone();
                push(vec![RefPush { src: Some(sha), dst: dst.clone(), force: true }])?;
                steps += 1;
            }
            push(vec![RefPush { src: Some(tip), dst: dst.clone(), force: true }])?;
            steps += 1;
            rest.retain(|(name, _)| *name != dst);
        }
        for batch in rest.chunks(IMPORT_BATCH) {
            push(batch.iter().map(|(dst, sha)| RefPush { src: Some(sha.clone()), dst: dst.clone(), force: true }).collect())?;
            steps += 1;
        }
        // Every object is here already: the next job's fetch skips the packs this pushed.
        git.skip_fetched(cache)?;
        Ok(json!({ "head": head, "refs": imported.len(), "steps": steps }))
    })();
    let _ = drop_imported(cache);
    result
}

/// The bytes of the cache's objects, packed and loose (`git count-objects`).
fn pack_bytes(cache: &Path) -> u64 {
    let out = git_at(cache).args(["count-objects", "-v"]).run().unwrap_or_default();
    let kib = |key: &str| out.lines().find_map(|line| line.strip_prefix(key)?.trim().parse::<u64>().ok()).unwrap_or(0);
    (kib("size: ") + kib("size-pack: ")) * 1024
}

/// `tip`'s first-parent history, oldest first.
fn first_parents(cache: &Path, tip: &str) -> Result<Vec<String>> {
    let out = git_at(cache).args(["rev-list", "--first-parent", "--reverse", tip]).run()?;
    Ok(out.lines().map(str::to_string).collect())
}

fn drop_imported(cache: &Path) -> Result<()> {
    let listed = git_at(cache).args(["for-each-ref", "--format=%(refname)", IMPORTED]).run()?;
    let script: String = listed.lines().filter(|n| !n.is_empty()).map(|name| format!("delete {name}\n")).collect();
    if script.is_empty() {
        return Ok(());
    }
    let input = scratch("import-refs");
    std::fs::write(&input, script).map_err(|e| Error::git("update-ref", e))?;
    let deleted = git_at(cache).args(["update-ref", "--stdin"]).run_files(Some(&input), None);
    let _ = std::fs::remove_file(&input);
    deleted
}

/// The answer a job row carries: `{ok, result}` or `{ok: false, reason, message}`.
pub fn job_answer(outcome: Result<Value>) -> (bool, String) {
    match outcome {
        Ok(result) => (true, json!({ "ok": true, "result": result }).to_string()),
        Err(error) => {
            let message = error.to_string();
            let answer = match error.reason() {
                Some(reason) => json!({ "ok": false, "reason": reason.as_str(), "message": message }),
                None => json!({ "ok": false, "message": message }),
            };
            (false, answer.to_string())
        }
    }
}

#[cfg(test)]
mod repack_tests {
    use super::{repack_rolls, repack_set};

    /// #EXP-2836: 47 pushes on an 800 MB base roll up without the base; the
    /// base is rewritten only once the rest reaches half of it.
    #[test]
    fn a_repack_leaves_the_base_pack_until_the_rest_is_half_of_it() {
        const MB: u64 = 1 << 20;
        let mut sizes = vec![800 * MB];
        sizes.extend(std::iter::repeat_n(MB, 47));
        assert_eq!(repack_set(&sizes), (1..48).collect::<Vec<_>>());
        let mut grown = vec![800 * MB];
        grown.extend(std::iter::repeat_n(10 * MB, 41));
        assert_eq!(repack_set(&grown).len(), 42, "410 MB on top: everything");
        // Equal packs (a young repo) all go together; one pack or a base and
        // a single small pack is nothing to do.
        assert_eq!(repack_set(&[1, 1, 1, 1]), vec![0, 1, 2, 3]);
        assert!(repack_set(&[5]).is_empty());
        assert!(repack_set(&[800 * MB, MB]).is_empty());
        // Tiers: 1 + 1 roll up; 100 and 1000 stay.
        assert_eq!(repack_set(&[1000, 1, 100, 1]), vec![1, 3]);
    }

    /// A row of equal big packs (the same files uploaded again and again)
    /// rolls up although the few small packs below are far smaller.
    #[test]
    fn a_repack_reaches_equal_big_packs_above_a_gap() {
        assert_eq!(repack_set(&[390, 5, 390, 390, 5]), vec![0, 1, 2, 3, 4]);
        assert_eq!(repack_set(&[5000, 5, 390, 390, 5]), vec![1, 2, 3, 4], "the base stays");
        assert!(repack_set(&[]).is_empty());
    }

    /// Smaller rolls stand behind the full one; none reads more than four
    /// uploads' worth, and the last one always fits.
    #[test]
    fn a_repack_has_smaller_rolls_to_fall_back_to() {
        assert_eq!(repack_rolls(&[390, 5, 390, 390, 5], 2000), vec![vec![0, 1, 2, 3, 4], vec![1, 4]]);
        assert_eq!(repack_rolls(&[390, 5, 390, 390, 5], 295), vec![vec![0, 1, 2, 3, 4], vec![1, 4]]);
        assert_eq!(repack_rolls(&[390, 5, 390, 390, 5], 294), vec![vec![1, 4]]);
        assert_eq!(repack_rolls(&[390, 5, 390, 390, 5], 400), vec![vec![0, 1, 2, 3, 4], vec![1, 4], vec![0, 1, 4]]);
        assert_eq!(repack_rolls(&[1, 1, 1], 2000), vec![vec![0, 1, 2]], "the same roll is tried once");
        // Many packs with nothing in common still become fewer.
        let mut row = vec![1];
        row.extend([100; 47]);
        assert_eq!(repack_rolls(&row, 2000).iter().map(Vec::len).collect::<Vec<_>>(), vec![48, 20]);
        assert_eq!(repack_rolls(&[200; 48], 2000).iter().map(Vec::len).collect::<Vec<_>>(), vec![10]);
        assert!(repack_rolls(&[5], 2000).is_empty());
        assert!(repack_rolls(&[1000, 1], 2000).is_empty(), "nothing to roll stays that way");
        assert!(repack_rolls(&[], 2000).is_empty());
    }
}

#[cfg(test)]
mod author_tests {
    use super::parse_author;

    #[test]
    fn parses_a_commit_author_line() {
        let id = parse_author("Ada Lovelace <1+ada@users.noreply.github.com>").unwrap();
        assert_eq!((id.name.as_str(), id.email.as_str()), ("Ada Lovelace", "1+ada@users.noreply.github.com"));
        assert!(parse_author("nobody").is_none());
        assert!(parse_author("<a@b>").is_none());
        assert!(parse_author("Name <not-an-email>").is_none());
    }
}

#[cfg(test)]
mod sync_remote_tests {
    use super::sync_remote;
    use serde_json::json;

    #[test]
    fn a_sync_remote_is_https_only() {
        assert!(sync_remote(&json!({ "url": "https://git.example.com/acme/app" })).is_ok());
        assert!(sync_remote(&json!({ "url": "HTTPS://git.example.com/acme/app" })).is_ok());
        for url in ["http://git.example.com/acme/app", "ssh://git@git.example.com/acme/app", "git@git.example.com:acme/app", "file:///srv/app.git", "ext::sh"] {
            assert!(sync_remote(&json!({ "url": url })).is_err(), "{url}");
        }
        // A local path only where the integration tests ask for it.
        assert_eq!(sync_remote(&json!({ "url": "/srv/app.git" })).is_ok(), cfg!(feature = "local-sync"));
    }
}
