//! The repository's Code and Commits tabs (`domain::code_view`,
//! code-view.json). Ports: iOS `CodeView` (+ `CodeTypes`), Android `CodeView`.
//!
//! The server's answers (refs, a folder, last commits, a readme, a blob, a
//! blame, the file list, a log) cross as the JSON text the platforms already
//! hold them as (their Codable / kotlinx models encode the same camelCase);
//! the screens come back as genUI JSON trees.

use std::collections::BTreeSet;

use domain::code_view as d;

use crate::{guard, int, parse_json, parse_opt_json, to_json, DcError, DcOption, DcResult};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum DcCodeRouteKind {
    #[default]
    Tree,
    Blob,
    Blame,
    Find,
}

/// Where the Code tab is.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCodeRoute {
    pub kind: DcCodeRouteKind,
    /// A branch, a tag or a commit sha.
    pub ref_name: String,
    /// Repo-relative, no slash at either end ('' = the root).
    pub path: String,
    /// `L16` / `L16-L22`.
    pub selection: Option<String>,
    /// A Markdown file's Code view; else Preview.
    pub plain: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCodeRepo {
    pub full_name: String,
    pub clone_url: String,
}

/// One Code tab screen's data (each `*_json` = the server's answer as JSON
/// text, None while absent).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCodeViewInput {
    pub repo: DcCodeRepo,
    pub route: DcCodeRoute,
    pub phone: bool,
    /// ISO now (blame ages).
    pub now: String,
    pub refs_json: Option<String>,
    /// The ref picker's server matches, each a ref as JSON (None = no query).
    pub ref_matches_json: Option<Vec<String>>,
    pub folder_json: Option<String>,
    pub last_commits_json: Option<String>,
    pub readme_json: Option<String>,
    pub blob_json: Option<String>,
    pub blame_json: Option<String>,
    pub files_json: Option<String>,
    pub expanded: Vec<String>,
    pub query: String,
    pub commit_count: Option<i64>,
    /// Still loading: `refs`, `folder`, `lastCommits`, `readme`, `blob`, `blame`, `files`.
    pub pending: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCodeViewScreen {
    pub title: String,
    pub tabs: bool,
    /// The genUI tree, JSON.
    pub tree_json: String,
}

/// The Commits tab's data.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcCodeCommitsInput {
    pub repo: DcCodeRepo,
    pub ref_name: String,
    pub path: String,
    pub phone: bool,
    pub utc_offset_minutes: i64,
    pub refs_json: Option<String>,
    pub ref_matches_json: Option<Vec<String>>,
    pub log_json: Option<String>,
    pub loading_more: bool,
    pub pending: Vec<String>,
}

/// A split `ref/path` splat.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCodeSplat {
    pub ref_name: String,
    pub path: String,
}

/// One day of a log: its commits as JSON (as given).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCodeCommitDay {
    pub id: String,
    pub title: String,
    pub commits_json: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcCodeFileModes {
    pub items: Vec<DcOption>,
    pub value: String,
}

impl From<DcCodeRouteKind> for d::CodeRouteKind {
    fn from(k: DcCodeRouteKind) -> Self {
        match k {
            DcCodeRouteKind::Tree => Self::Tree,
            DcCodeRouteKind::Blob => Self::Blob,
            DcCodeRouteKind::Blame => Self::Blame,
            DcCodeRouteKind::Find => Self::Find,
        }
    }
}

impl From<DcCodeRoute> for d::CodeRoute {
    fn from(r: DcCodeRoute) -> Self {
        let DcCodeRoute { kind, ref_name, path, selection, plain } = r;
        d::CodeRoute { kind: kind.into(), r#ref: ref_name, path, selection, plain }
    }
}

impl From<DcCodeRepo> for d::CodeViewRepo {
    fn from(r: DcCodeRepo) -> Self {
        let DcCodeRepo { full_name, clone_url } = r;
        d::CodeViewRepo { full_name, clone_url }
    }
}

fn parse_list(items: Option<Vec<String>>) -> DcResult<Option<Vec<serde_json::Value>>> {
    items.map(|items| items.iter().map(|item| parse_json(item)).collect()).transpose()
}

fn view_input(input: DcCodeViewInput) -> DcResult<d::CodeViewInput> {
    let DcCodeViewInput {
        repo,
        route,
        phone,
        now,
        refs_json,
        ref_matches_json,
        folder_json,
        last_commits_json,
        readme_json,
        blob_json,
        blame_json,
        files_json,
        expanded,
        query,
        commit_count,
        pending,
    } = input;
    Ok(d::CodeViewInput {
        repo: repo.into(),
        route: route.into(),
        phone,
        now,
        refs: parse_opt_json(refs_json)?,
        ref_matches: parse_list(ref_matches_json)?,
        folder: parse_opt_json(folder_json)?,
        last_commits: parse_opt_json(last_commits_json)?,
        readme: parse_opt_json(readme_json)?,
        blob: parse_opt_json(blob_json)?,
        blame: parse_opt_json(blame_json)?,
        files: parse_opt_json(files_json)?,
        expanded,
        query,
        commit_count,
        pending,
    })
}

fn commits_input(input: DcCodeCommitsInput) -> DcResult<d::CodeCommitsInput> {
    let DcCodeCommitsInput { repo, ref_name, path, phone, utc_offset_minutes, refs_json, ref_matches_json, log_json, loading_more, pending } =
        input;
    Ok(d::CodeCommitsInput {
        repo: repo.into(),
        r#ref: ref_name,
        path,
        phone,
        utc_offset_minutes,
        refs: parse_opt_json(refs_json)?,
        ref_matches: parse_list(ref_matches_json)?,
        log: parse_opt_json(log_json)?,
        loading_more,
        pending,
    })
}

// ── exports ──────────────────────────────────────────────────────────────

/// code-view.json `copy.<path>` (dotted), `""` when absent.
#[uniffi::export]
pub fn code_view_copy(path: String) -> DcResult<String> {
    guard(|| Ok(d::copy(&path).to_string()))
}

/// Every event name the trees fire (a host registering them).
#[uniffi::export]
pub fn code_view_events() -> DcResult<Vec<String>> {
    guard(|| Ok(d::events::ALL.iter().map(|event| (*event).to_string()).collect()))
}

/// THE Code tab screen for a route.
#[uniffi::export]
pub fn code_view_screen(input: DcCodeViewInput) -> DcResult<DcCodeViewScreen> {
    guard(|| {
        let d::CodeViewScreen { title, tabs, tree } = d::code_view_screen(&view_input(input)?);
        Ok(DcCodeViewScreen { title, tabs, tree_json: to_json(&tree) })
    })
}

/// The Commits tab (History), a genUI tree as JSON.
#[uniffi::export]
pub fn code_commits_tree(input: DcCodeCommitsInput) -> DcResult<String> {
    guard(|| Ok(to_json(&d::code_commits_tree(&commits_input(input)?))))
}

/// Go to file's order for `query`.
#[uniffi::export]
pub fn code_rank_goto_paths(paths: Vec<String>, query: String) -> DcResult<Vec<String>> {
    guard(|| Ok(d::rank_goto_paths(&paths, &query)))
}

/// The last segment of a path.
#[uniffi::export]
pub fn code_base_name(path: String) -> DcResult<String> {
    guard(|| Ok(d::base_name(&path).to_string()))
}

/// A path without its last segment ('' at the root).
#[uniffi::export]
pub fn code_parent_path(path: String) -> DcResult<String> {
    guard(|| Ok(d::parent_path(&path).to_string()))
}

/// The ref names a splat could start with, longest first.
#[uniffi::export]
pub fn code_splat_candidates(splat: String) -> DcResult<Vec<String>> {
    guard(|| Ok(d::code_splat_candidates(&splat)))
}

/// A `ref/path` splat split by the known ref names.
#[uniffi::export]
pub fn code_parse_splat(splat: String, ref_names: Vec<String>) -> DcResult<DcCodeSplat> {
    guard(|| {
        let (ref_name, path) = d::parse_code_splat(&splat, &ref_names);
        Ok(DcCodeSplat { ref_name, path })
    })
}

/// A Code tab link (`blob/main/src/a.rs#L3`).
#[uniffi::export]
pub fn code_href(kind: String, ref_name: String, path: String, selection: Option<String>) -> DcResult<String> {
    guard(|| Ok(d::code_href(&kind, &ref_name, &path, selection.as_deref())))
}

/// `1.2 KB`.
#[uniffi::export]
pub fn code_format_bytes(bytes: f64) -> DcResult<String> {
    guard(|| Ok(d::format_bytes(bytes)))
}

/// `12,345`.
#[uniffi::export]
pub fn code_group_thousands(value: i64) -> DcResult<String> {
    guard(|| Ok(d::group_thousands(value)))
}

/// Lines of code (non-blank lines).
#[uniffi::export]
pub fn code_loc(text: String) -> DcResult<i64> {
    guard(|| Ok(d::code_loc(&text)))
}

/// `3 days ago`-style short age.
#[uniffi::export]
pub fn code_short_age(at: String, now: String) -> DcResult<String> {
    guard(|| Ok(d::short_age(&at, &now)))
}

#[uniffi::export]
pub fn code_is_markdown_path(path: String) -> DcResult<bool> {
    guard(|| Ok(d::is_markdown_path(&path)))
}

#[uniffi::export]
pub fn code_short_sha(sha: String) -> DcResult<String> {
    guard(|| Ok(d::short_sha(&sha)))
}

/// A commit's author (JSON commit).
#[uniffi::export]
pub fn code_commit_author(commit_json: String) -> DcResult<String> {
    guard(|| Ok(d::commit_author(&parse_json(&commit_json)?)))
}

/// A blob's info line (JSON blob).
#[uniffi::export]
pub fn code_blob_info(blob_json: String) -> DcResult<String> {
    guard(|| Ok(d::blob_info(&parse_json(&blob_json)?)))
}

/// A log's commits (JSON array) grouped by local day.
#[uniffi::export]
pub fn code_commit_days(commits_json: String, utc_offset_minutes: i64) -> DcResult<Vec<DcCodeCommitDay>> {
    guard(|| {
        let commits = match parse_json(&commits_json)? {
            serde_json::Value::Array(commits) => commits,
            _ => return Err(DcError::Json { reason: "commits_json is not an array".into() }),
        };
        Ok(d::commit_days(&commits, utc_offset_minutes)
            .into_iter()
            .map(|day| DcCodeCommitDay { id: day.id, title: day.title, commits_json: day.commits.into_iter().map(to_json).collect() })
            .collect())
    })
}

/// The default tab once refs are known: Code when a commit exists.
#[uniffi::export]
pub fn code_has_commits(refs_json: Option<String>) -> DcResult<Option<bool>> {
    guard(|| Ok(d::code_has_commits(parse_opt_json(refs_json)?.as_ref())))
}

/// The left Tree's items (genUI `TreeItem`s, JSON array).
#[uniffi::export]
pub fn code_tree_items(paths: Vec<String>, open: Vec<String>) -> DcResult<String> {
    guard(|| {
        let open: BTreeSet<String> = open.into_iter().collect();
        Ok(to_json(&serde_json::Value::Array(d::code_tree_items(&paths, &open))))
    })
}

/// The open folders of the left Tree, sorted.
#[uniffi::export]
pub fn code_tree_open(route: DcCodeRoute, expanded: Vec<String>) -> DcResult<Vec<String>> {
    guard(|| Ok(d::code_tree_open(&route.into(), &expanded).into_iter().collect()))
}

/// A file's modes (Code | Blame, Markdown Preview first) and the current one.
#[uniffi::export]
pub fn code_file_modes(route: DcCodeRoute) -> DcResult<DcCodeFileModes> {
    guard(|| {
        let (items, value) = d::file_modes(&route.into());
        Ok(DcCodeFileModes {
            items: items.into_iter().map(|(label, value)| DcOption { label: label.into(), value: value.into() }).collect(),
            value: value.into(),
        })
    })
}

/// `splatMaxCandidates`.
#[uniffi::export]
pub fn code_splat_max_candidates() -> DcResult<i64> {
    guard(|| Ok(int(d::CODE_SPLAT_MAX_CANDIDATES)))
}
