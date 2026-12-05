//! The unified-diff model (`domain::diff`, fixtures/diff/cases.json +
//! summary.json) and its file tree (`domain::diff_tree`, diff/tree.json).
//! Ports: iOS `Diff` + `DiffTree`, Android `Diff` + `DiffTree`.
//!
//! Counts and line numbers are 32-bit (the ports' `Int`): the model clamps
//! every count to `diffLineMax` = `i32::MAX`.

use domain::diff as d;
use domain::diff_tree as t;

use crate::{guard, int, DcResult};

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcDiffStatus {
    Added,
    Removed,
    Modified,
    Renamed,
    Copied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcDiffLineKind {
    Add,
    Del,
    Context,
    Meta,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDiffLine {
    pub kind: DcDiffLineKind,
    pub old_no: Option<i32>,
    pub new_no: Option<i32>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDiffHunk {
    pub old_start: i32,
    pub old_lines: i32,
    pub new_start: i32,
    pub new_lines: i32,
    pub header: String,
    pub lines: Vec<DcDiffLine>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDiffFile {
    pub path: String,
    pub previous_path: Option<String>,
    pub status: DcDiffStatus,
    pub additions: i32,
    pub deletions: i32,
    pub binary: bool,
    pub hunks: Vec<DcDiffHunk>,
}

/// A parsed diff (iOS `Diff.Parsed`).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDiffParsed {
    pub files: Vec<DcDiffFile>,
    pub truncated_lines: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDiffTotals {
    pub files: i64,
    pub additions: i32,
    pub deletions: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DcDiffTreeKind {
    Dir,
    File,
}

/// A tree row: a directory (possibly a compacted chain) or a file.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DcDiffTreeNode {
    pub kind: DcDiffTreeKind,
    pub path: String,
    pub name: String,
    pub additions: i32,
    pub deletions: i32,
    pub files: i64,
    /// The index into the input files; None for a directory.
    pub index: Option<i64>,
    pub children: Vec<DcDiffTreeNode>,
}

// ── conversions ──────────────────────────────────────────────────────────

/// A model count (≤ `DIFF_LINE_MAX` = `i32::MAX`) for the binding.
fn n32(n: u32) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// A binding count back (a negative one is 0).
fn u(n: i32) -> u32 {
    n.max(0) as u32
}

impl From<d::DiffStatus> for DcDiffStatus {
    fn from(s: d::DiffStatus) -> Self {
        match s {
            d::DiffStatus::Added => Self::Added,
            d::DiffStatus::Removed => Self::Removed,
            d::DiffStatus::Modified => Self::Modified,
            d::DiffStatus::Renamed => Self::Renamed,
            d::DiffStatus::Copied => Self::Copied,
        }
    }
}

impl From<DcDiffStatus> for d::DiffStatus {
    fn from(s: DcDiffStatus) -> Self {
        match s {
            DcDiffStatus::Added => Self::Added,
            DcDiffStatus::Removed => Self::Removed,
            DcDiffStatus::Modified => Self::Modified,
            DcDiffStatus::Renamed => Self::Renamed,
            DcDiffStatus::Copied => Self::Copied,
        }
    }
}

impl From<d::DiffLineKind> for DcDiffLineKind {
    fn from(k: d::DiffLineKind) -> Self {
        match k {
            d::DiffLineKind::Add => Self::Add,
            d::DiffLineKind::Del => Self::Del,
            d::DiffLineKind::Context => Self::Context,
            d::DiffLineKind::Meta => Self::Meta,
        }
    }
}

impl From<DcDiffLineKind> for d::DiffLineKind {
    fn from(k: DcDiffLineKind) -> Self {
        match k {
            DcDiffLineKind::Add => Self::Add,
            DcDiffLineKind::Del => Self::Del,
            DcDiffLineKind::Context => Self::Context,
            DcDiffLineKind::Meta => Self::Meta,
        }
    }
}

impl From<d::DiffLine> for DcDiffLine {
    fn from(l: d::DiffLine) -> Self {
        let d::DiffLine { kind, old_no, new_no, text } = l;
        DcDiffLine { kind: kind.into(), old_no: old_no.map(n32), new_no: new_no.map(n32), text }
    }
}

impl From<DcDiffLine> for d::DiffLine {
    fn from(l: DcDiffLine) -> Self {
        let DcDiffLine { kind, old_no, new_no, text } = l;
        d::DiffLine { kind: kind.into(), old_no: old_no.map(u), new_no: new_no.map(u), text }
    }
}

impl From<d::DiffHunk> for DcDiffHunk {
    fn from(h: d::DiffHunk) -> Self {
        let d::DiffHunk { old_start, old_lines, new_start, new_lines, header, lines } = h;
        DcDiffHunk {
            old_start: n32(old_start),
            old_lines: n32(old_lines),
            new_start: n32(new_start),
            new_lines: n32(new_lines),
            header,
            lines: lines.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<DcDiffHunk> for d::DiffHunk {
    fn from(h: DcDiffHunk) -> Self {
        let DcDiffHunk { old_start, old_lines, new_start, new_lines, header, lines } = h;
        d::DiffHunk {
            old_start: u(old_start),
            old_lines: u(old_lines),
            new_start: u(new_start),
            new_lines: u(new_lines),
            header,
            lines: lines.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<d::DiffFile> for DcDiffFile {
    fn from(f: d::DiffFile) -> Self {
        let d::DiffFile { path, previous_path, status, additions, deletions, binary, hunks } = f;
        DcDiffFile {
            path,
            previous_path,
            status: status.into(),
            additions: n32(additions),
            deletions: n32(deletions),
            binary,
            hunks: hunks.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<DcDiffFile> for d::DiffFile {
    fn from(f: DcDiffFile) -> Self {
        let DcDiffFile { path, previous_path, status, additions, deletions, binary, hunks } = f;
        d::DiffFile {
            path,
            previous_path,
            status: status.into(),
            additions: u(additions),
            deletions: u(deletions),
            binary,
            hunks: hunks.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<d::Diff> for DcDiffParsed {
    fn from(p: d::Diff) -> Self {
        let d::Diff { files, truncated_lines } = p;
        DcDiffParsed { files: files.into_iter().map(Into::into).collect(), truncated_lines: truncated_lines.map(n32) }
    }
}

impl From<DcDiffParsed> for d::Diff {
    fn from(p: DcDiffParsed) -> Self {
        let DcDiffParsed { files, truncated_lines } = p;
        d::Diff { files: files.into_iter().map(Into::into).collect(), truncated_lines: truncated_lines.map(u) }
    }
}

impl From<t::DiffTreeNode> for DcDiffTreeNode {
    fn from(n: t::DiffTreeNode) -> Self {
        let t::DiffTreeNode { kind, path, name, additions, deletions, files, index, children } = n;
        DcDiffTreeNode {
            kind: match kind {
                t::DiffTreeKind::Dir => DcDiffTreeKind::Dir,
                t::DiffTreeKind::File => DcDiffTreeKind::File,
            },
            path,
            name,
            additions: n32(additions),
            deletions: n32(deletions),
            files: int(files),
            index: index.map(int),
            children: children.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<DcDiffTreeNode> for t::DiffTreeNode {
    fn from(n: DcDiffTreeNode) -> Self {
        let DcDiffTreeNode { kind, path, name, additions, deletions, files, index, children } = n;
        t::DiffTreeNode {
            kind: match kind {
                DcDiffTreeKind::Dir => t::DiffTreeKind::Dir,
                DcDiffTreeKind::File => t::DiffTreeKind::File,
            },
            path,
            name,
            additions: u(additions),
            deletions: u(deletions),
            files: files.max(0) as usize,
            index: index.map(|i| i.max(0) as usize),
            children: children.into_iter().map(Into::into).collect(),
        }
    }
}

fn files_of(files: Vec<DcDiffFile>) -> Vec<d::DiffFile> {
    files.into_iter().map(Into::into).collect()
}

// ── exports ──────────────────────────────────────────────────────────────

/// `diffLineMax`: every count clamps to it.
#[uniffi::export]
pub fn diff_line_max() -> DcResult<i32> {
    guard(|| Ok(n32(d::DIFF_LINE_MAX)))
}

/// `parse`: a unified diff (git or plain), truncation marker honoured.
#[uniffi::export]
pub fn diff_parse(text: String) -> DcResult<DcDiffParsed> {
    guard(|| Ok(d::parse_diff(&text).into()))
}

/// #EXP-2453: `parse` as ONE byte payload, for a screen that renders the
/// whole diff: a `DcDiffParsed` crosses record by record (~1 µs a line on
/// iOS), this crosses as one copy. Every per-file and per-hunk label the
/// renderer asks for rides along, so drawing a diff makes no further call.
/// Layout (little-endian; `str` = u32 byte length + UTF-8; `opt` = u8 0/1):
///   i32 truncated lines (-1 = whole), u32 files, then per file:
///     str path, opt str previous path, u8 status (DcDiffStatus order),
///     u32 additions, u32 deletions, u8 binary, str additions label,
///     str deletions label, u32 hunks, then per hunk:
///       u32 old start, u32 old lines, u32 new start, u32 new lines,
///       str header, u32 unchanged lines above it (`unchangedBefore` for the
///       first, else `unchangedBetween` the previous and it), str its
///       `unchangedLabel` (empty when 0), u32 lines, then per line:
///         u8 kind (DcDiffLineKind order), i32 old no (-1 = none),
///         i32 new no (-1 = none), str text.
#[uniffi::export]
pub fn diff_parse_compact(text: String) -> DcResult<Vec<u8>> {
    guard(|| Ok(compact(&d::parse_diff(&text))))
}

fn compact(diff: &d::Diff) -> Vec<u8> {
    fn u32_(out: &mut Vec<u8>, n: u32) {
        out.extend_from_slice(&n.to_le_bytes());
    }
    fn i32_(out: &mut Vec<u8>, n: Option<u32>) {
        out.extend_from_slice(&n.map_or(-1, |n| n.min(i32::MAX as u32) as i32).to_le_bytes());
    }
    fn str_(out: &mut Vec<u8>, s: &str) {
        u32_(out, u32::try_from(s.len()).unwrap_or(u32::MAX));
        out.extend_from_slice(s.as_bytes());
    }
    let mut out = Vec::with_capacity(64 + diff.files.len() * 64);
    i32_(&mut out, diff.truncated_lines);
    u32_(&mut out, u32::try_from(diff.files.len()).unwrap_or(u32::MAX));
    for file in &diff.files {
        str_(&mut out, &file.path);
        match &file.previous_path {
            Some(previous) => {
                out.push(1);
                str_(&mut out, previous);
            }
            None => out.push(0),
        }
        out.push(match file.status {
            d::DiffStatus::Added => 0,
            d::DiffStatus::Removed => 1,
            d::DiffStatus::Modified => 2,
            d::DiffStatus::Renamed => 3,
            d::DiffStatus::Copied => 4,
        });
        u32_(&mut out, file.additions);
        u32_(&mut out, file.deletions);
        out.push(u8::from(file.binary));
        str_(&mut out, &d::additions_label(file.additions));
        str_(&mut out, &d::deletions_label(file.deletions));
        u32_(&mut out, u32::try_from(file.hunks.len()).unwrap_or(u32::MAX));
        for (index, hunk) in file.hunks.iter().enumerate() {
            u32_(&mut out, hunk.old_start);
            u32_(&mut out, hunk.old_lines);
            u32_(&mut out, hunk.new_start);
            u32_(&mut out, hunk.new_lines);
            str_(&mut out, &hunk.header);
            let gap = match index {
                0 => d::unchanged_before(hunk),
                _ => d::unchanged_between(&file.hunks[index - 1], hunk),
            };
            u32_(&mut out, gap);
            str_(&mut out, &if gap > 0 { d::unchanged_label(gap) } else { String::new() });
            u32_(&mut out, u32::try_from(hunk.lines.len()).unwrap_or(u32::MAX));
            for line in &hunk.lines {
                out.push(match line.kind {
                    d::DiffLineKind::Add => 0,
                    d::DiffLineKind::Del => 1,
                    d::DiffLineKind::Context => 2,
                    d::DiffLineKind::Meta => 3,
                });
                i32_(&mut out, line.old_no);
                i32_(&mut out, line.new_no);
                str_(&mut out, &line.text);
            }
        }
    }
    out
}

/// `parsePatch`: one file's hunks (a GitHub PullFile's `patch`).
#[uniffi::export]
pub fn diff_parse_patch(path: String, status: DcDiffStatus, patch: Option<String>) -> DcResult<DcDiffFile> {
    guard(|| Ok(d::parse_patch(&path, status.into(), patch.as_deref()).into()))
}

/// `fromPullFile`: one GitHub PullFile.
#[uniffi::export]
pub fn diff_from_pull_file(
    filename: String,
    previous_filename: Option<String>,
    status: String,
    additions: i64,
    deletions: i64,
    patch: Option<String>,
) -> DcResult<DcDiffFile> {
    guard(|| Ok(d::from_pull_file(&filename, previous_filename.as_deref(), &status, additions, deletions, patch.as_deref()).into()))
}

/// `totals`: files, additions, deletions.
#[uniffi::export]
pub fn diff_totals(files: Vec<DcDiffFile>) -> DcResult<DcDiffTotals> {
    guard(|| {
        let d::Totals { files, additions, deletions } = d::totals(&files_of(files));
        Ok(DcDiffTotals { files: int(files), additions: n32(additions), deletions: n32(deletions) })
    })
}

/// `mergeFilesByPath`: one file per path, hunks in order.
#[uniffi::export]
pub fn diff_merge_files_by_path(files: Vec<DcDiffFile>) -> DcResult<Vec<DcDiffFile>> {
    guard(|| Ok(d::merge_files_by_path(&files_of(files)).into_iter().map(Into::into).collect()))
}

/// The unchanged lines before a file's first hunk.
#[uniffi::export]
pub fn diff_unchanged_before(first: DcDiffHunk) -> DcResult<i32> {
    guard(|| Ok(n32(d::unchanged_before(&first.into()))))
}

/// The unchanged lines between two hunks.
#[uniffi::export]
pub fn diff_unchanged_between(prev: DcDiffHunk, next: DcDiffHunk) -> DcResult<i32> {
    guard(|| Ok(n32(d::unchanged_between(&prev.into(), &next.into()))))
}

/// `12 unchanged lines`.
#[uniffi::export]
pub fn diff_unchanged_label(n: i32) -> DcResult<String> {
    guard(|| Ok(d::unchanged_label(u(n))))
}

/// `+12`.
#[uniffi::export]
pub fn diff_additions_label(n: i32) -> DcResult<String> {
    guard(|| Ok(d::additions_label(u(n))))
}

/// `−3` (a real minus).
#[uniffi::export]
pub fn diff_deletions_label(n: i32) -> DcResult<String> {
    guard(|| Ok(d::deletions_label(u(n))))
}

/// `3 files +12 −3` (contract's no-changes line at 0 files).
#[uniffi::export]
pub fn diff_summary_label(files: i64, additions: i32, deletions: i32) -> DcResult<String> {
    guard(|| Ok(d::summary_label(files.max(0) as usize, u(additions), u(deletions))))
}

/// `render`: the fixture's canonical lines of a parsed diff.
#[uniffi::export]
pub fn diff_render(parsed: DcDiffParsed) -> DcResult<Vec<String>> {
    guard(|| Ok(d::render_diff(&parsed.into())))
}

/// `fileTree`: the files as a tree (or, with a query, the flat matches).
#[uniffi::export]
pub fn diff_file_tree(files: Vec<DcDiffFile>, query: String) -> DcResult<Vec<DcDiffTreeNode>> {
    guard(|| Ok(t::diff_file_tree(&files_of(files), &query).into_iter().map(Into::into).collect()))
}

/// #EXP-2453: `fileTree` over bytes both ways (a tree crosses record by
/// record at ~1 µs a node on iOS, a filter keystroke rebuilds it). In: u32
/// files, then per file: str path, u32 additions, u32 deletions. Out: u32
/// roots, then per node in preorder: u8 kind (DcDiffTreeKind order), str path,
/// str name, u32 additions, u32 deletions, u32 files, i32 index (-1 = a
/// directory), u32 children (`str` = u32 byte length + UTF-8; little-endian).
#[uniffi::export]
pub fn diff_file_tree_compact(files: Vec<u8>, query: String) -> DcResult<Vec<u8>> {
    struct Row {
        path: String,
        additions: u32,
        deletions: u32,
    }
    impl t::DiffTreeRow for Row {
        fn path(&self) -> &str {
            &self.path
        }
        fn additions(&self) -> u32 {
            self.additions
        }
        fn deletions(&self) -> u32 {
            self.deletions
        }
    }
    fn bad() -> crate::DcError {
        crate::DcError::Json { reason: "malformed file list".into() }
    }
    fn write(nodes: &[t::DiffTreeNode], out: &mut Vec<u8>) {
        out.extend_from_slice(&u32::try_from(nodes.len()).unwrap_or(u32::MAX).to_le_bytes());
        for node in nodes {
            out.push(match node.kind {
                t::DiffTreeKind::Dir => 0,
                t::DiffTreeKind::File => 1,
            });
            for text in [&node.path, &node.name] {
                out.extend_from_slice(&u32::try_from(text.len()).unwrap_or(u32::MAX).to_le_bytes());
                out.extend_from_slice(text.as_bytes());
            }
            out.extend_from_slice(&node.additions.to_le_bytes());
            out.extend_from_slice(&node.deletions.to_le_bytes());
            out.extend_from_slice(&u32::try_from(node.files).unwrap_or(u32::MAX).to_le_bytes());
            let index = node.index.map_or(-1, |i| i32::try_from(i).unwrap_or(i32::MAX));
            out.extend_from_slice(&index.to_le_bytes());
            write(&node.children, out);
        }
    }
    guard(|| {
        let mut at = 0usize;
        let mut take = |n: usize| -> DcResult<&[u8]> {
            let bytes = files.get(at..at + n).ok_or_else(bad)?;
            at += n;
            Ok(bytes)
        };
        fn word(bytes: &[u8]) -> u32 {
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        }
        let count = word(take(4)?) as usize;
        let mut rows = Vec::with_capacity(count.min(files.len() / 12));
        for _ in 0..count {
            let len = word(take(4)?) as usize;
            let path = String::from_utf8(take(len)?.to_vec()).map_err(|_| bad())?;
            rows.push(Row { path, additions: word(take(4)?), deletions: word(take(4)?) });
        }
        drop(take);
        if at != files.len() {
            return Err(bad());
        }
        let mut out = Vec::with_capacity(16 + count * 48);
        write(&t::diff_file_tree(&rows, &query), &mut out);
        Ok(out)
    })
}

/// `render` of a tree: the fixture's canonical lines.
#[uniffi::export]
pub fn diff_render_tree(nodes: Vec<DcDiffTreeNode>) -> DcResult<Vec<String>> {
    guard(|| {
        let nodes: Vec<t::DiffTreeNode> = nodes.into_iter().map(Into::into).collect();
        Ok(t::render_diff_tree(&nodes))
    })
}
