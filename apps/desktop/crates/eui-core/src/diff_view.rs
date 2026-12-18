//! #EDE-358 (packages/exponential-ui/docs/diff-graph-contract.md §1): the
//! Diff model, the TS reference's `src/diff.ts`; both replay
//! `fixtures/diff.json`. [`diff_model`]: ONE file's hunks-only patch
//! (GitHub's PullFile `patch`) → its rows (gap, hunk, add, del, context,
//! meta) by the app's `parsePatch` rules; [`diff_note`]: the strings.json id
//! a Diff without rows shows; [`diff_path_parts`], [`diff_count_labels`]:
//! the header's path halves and `+N` / `−M`.

use serde_json::{json, Value};

/// style.json `diff` (px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiffGeometry {
    pub header_height: f64,
    pub line_height: f64,
    pub gutter_width: f64,
    pub sign_width: f64,
    pub padding_x: f64,
}

pub const DIFF_VIEW: DiffGeometry = DiffGeometry { header_height: 28.0, line_height: 18.0, gutter_width: 40.0, sign_width: 16.0, padding_x: 12.0 };

/// Every line number and count saturates here (i32::MAX), as the app's model.
pub const DIFF_LINE_MAX: i64 = 2_147_483_647;

/// With more rows than this the body paints without syntax colours.
pub const DIFF_TOKENIZE_MAX_ROWS: usize = 1500;

pub const DIFF_STATUSES: [&str; 5] = ["added", "removed", "modified", "renamed", "copied"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffRowKind {
    Gap,
    Hunk,
    Add,
    Del,
    Context,
    Meta,
}

impl DiffRowKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DiffRowKind::Gap => "gap",
            DiffRowKind::Hunk => "hunk",
            DiffRowKind::Add => "add",
            DiffRowKind::Del => "del",
            DiffRowKind::Context => "context",
            DiffRowKind::Meta => "meta",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiffRow {
    pub kind: DiffRowKind,
    /// 1-based old-side number (`del`, `context`).
    pub old: Option<i64>,
    /// 1-based new-side number (`add`, `context`).
    pub new: Option<i64>,
    /// The line without its sign; a `hunk` row = the verbatim `@@` line; `gap` = "".
    pub text: String,
    /// `gap`: the unchanged lines it stands for; else 0.
    pub count: i64,
}

impl DiffRow {
    pub fn to_json(&self) -> Value {
        json!({"kind": self.kind.as_str(), "old": self.old, "new": self.new, "text": self.text, "count": self.count})
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DiffModel {
    pub additions: usize,
    pub deletions: usize,
    pub binary: bool,
    pub rows: Vec<DiffRow>,
}

impl DiffModel {
    pub fn to_json(&self) -> Value {
        json!({"additions": self.additions, "deletions": self.deletions, "binary": self.binary, "rows": self.rows.iter().map(DiffRow::to_json).collect::<Vec<_>>()})
    }
}

/// An unknown or missing status reads `modified`.
pub fn diff_status_of(value: Option<&Value>) -> &'static str {
    let s = value.and_then(Value::as_str).unwrap_or("");
    DIFF_STATUSES.iter().find(|v| **v == s).copied().unwrap_or("modified")
}

/// The header's one-letter status (`A`, `D`, `M`, `R`, `C`).
pub fn diff_status_letter(status: &str) -> &'static str {
    match status {
        "added" => "A",
        "removed" => "D",
        "renamed" => "R",
        "copied" => "C",
        _ => "M",
    }
}

fn clamp_digits(digits: &str) -> i64 {
    match digits.parse::<u64>() {
        Ok(n) => (n.min(DIFF_LINE_MAX as u64)) as i64,
        Err(_) => DIFF_LINE_MAX,
    }
}

fn step(n: i64) -> i64 {
    if n >= DIFF_LINE_MAX {
        DIFF_LINE_MAX
    } else {
        n + 1
    }
}

/// `^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@` (ASCII digits) → the four
/// numbers, a missing count = 1.
fn hunk_header(line: &str) -> Option<(i64, i64, i64, i64)> {
    fn digits(s: &str) -> (&str, &str) {
        let end = s.bytes().position(|b| !b.is_ascii_digit()).unwrap_or(s.len());
        (&s[..end], &s[end..])
    }
    fn range(s: &str) -> Option<(i64, i64, &str)> {
        let (start, rest) = digits(s);
        if start.is_empty() {
            return None;
        }
        if let Some(after) = rest.strip_prefix(',') {
            let (count, rest2) = digits(after);
            if !count.is_empty() {
                return Some((clamp_digits(start), clamp_digits(count), rest2));
            }
        }
        Some((clamp_digits(start), 1, rest))
    }
    let rest = line.strip_prefix("@@ -")?;
    let (old_start, old_lines, rest) = range(rest)?;
    let rest = rest.strip_prefix(" +")?;
    let (new_start, new_lines, rest) = range(rest)?;
    rest.starts_with(" @@").then_some((old_start, old_lines, new_start, new_lines))
}

/// The patch → its rows (contract §1): a `gap` row before each hunk whose
/// skipped context is > 0, the `hunk` row, then its lines bounded by the
/// header's counts (`\` notes never count). A line past the counts ends the
/// hunk; before any hunk `Binary files …` / `GIT binary patch` marks the
/// file binary. Not a string = empty.
pub fn diff_model(patch: Option<&Value>) -> DiffModel {
    let mut model = DiffModel::default();
    let Some(patch) = patch.and_then(Value::as_str).filter(|p| !p.is_empty()) else {
        return model;
    };
    let mut in_hunk = false;
    let mut hunks = 0usize;
    let mut prev_end: i64 = 0;
    let (mut rem_old, mut rem_new): (i64, i64) = (0, 0);
    let (mut old_no, mut new_no): (i64, i64) = (0, 0);
    let row = |kind, old, new, text: &str, count| DiffRow { kind, old, new, text: text.to_string(), count };
    for raw in patch.split('\n') {
        if raw.starts_with("@@") {
            in_hunk = false;
            rem_old = 0;
            rem_new = 0;
            let Some((old_start, old_lines, new_start, new_lines)) = hunk_header(raw) else { continue };
            let skipped = (if hunks == 0 { new_start - 1 } else { new_start - prev_end }).max(0);
            if skipped > 0 {
                model.rows.push(row(DiffRowKind::Gap, None, None, "", skipped));
            }
            model.rows.push(row(DiffRowKind::Hunk, None, None, raw, 0));
            hunks += 1;
            prev_end = (new_start + new_lines).min(DIFF_LINE_MAX);
            in_hunk = true;
            rem_old = old_lines;
            rem_new = new_lines;
            old_no = old_start;
            new_no = new_start;
            continue;
        }
        if in_hunk && raw.starts_with('\\') {
            let text = raw.strip_prefix("\\ ").unwrap_or(&raw[1..]);
            model.rows.push(row(DiffRowKind::Meta, None, None, text, 0));
            continue;
        }
        if in_hunk && (rem_old > 0 || rem_new > 0) {
            if let Some(text) = raw.strip_prefix('+') {
                model.additions += 1;
                model.rows.push(row(DiffRowKind::Add, None, Some(new_no), text, 0));
                new_no = step(new_no);
                rem_new -= 1;
                continue;
            }
            if let Some(text) = raw.strip_prefix('-') {
                model.deletions += 1;
                model.rows.push(row(DiffRowKind::Del, Some(old_no), None, text, 0));
                old_no = step(old_no);
                rem_old -= 1;
                continue;
            }
            if raw.is_empty() || raw.starts_with(' ') {
                model.rows.push(row(DiffRowKind::Context, Some(old_no), Some(new_no), raw.get(1..).unwrap_or(""), 0));
                old_no = step(old_no);
                new_no = step(new_no);
                rem_old -= 1;
                rem_new -= 1;
                continue;
            }
            in_hunk = false;
            rem_old = 0;
            rem_new = 0;
        }
        if hunks == 0 && (raw.starts_with("Binary files ") || raw.starts_with("GIT binary patch")) {
            model.binary = true;
        }
    }
    model
}

/// What a Diff with no rows says (the strings.json id; the app's `noHunksNote`).
pub fn diff_note(model: &DiffModel, status: Option<&Value>) -> &'static str {
    if model.binary {
        return "diffBinary";
    }
    match diff_status_of(status) {
        "added" => "diffEmptyAdded",
        "removed" => "diffRemoved",
        "renamed" => "diffRenamed",
        "copied" => "diffCopied",
        _ => "diffNoText",
    }
}

/// The header's path halves: the directory (with its trailing `/`, muted)
/// and the basename.
pub fn diff_path_parts(path: Option<&Value>) -> (String, String) {
    let text = path.and_then(Value::as_str).unwrap_or("");
    match text.rfind('/') {
        Some(slash) => (text[..=slash].to_string(), text[slash + 1..].to_string()),
        None => (String::new(), text.to_string()),
    }
}

/// `+12` and `−3` (U+2212 MINUS SIGN, as the app).
pub fn diff_count_labels(model: &DiffModel) -> (String, String) {
    (format!("+{}", model.additions), format!("\u{2212}{}", model.deletions))
}

/// The language a Diff colours its code in: `language` when set, else from
/// its `path` (`code::code_language_for_path`).
pub fn diff_language(language: Option<&Value>, path: Option<&Value>) -> String {
    crate::code::code_block_language(language.and_then(Value::as_str), Some(path.and_then(Value::as_str).unwrap_or("")))
}

/// Whether a Diff with this language and row count tokenizes its lines
/// (contract §1: a language other than `plain` and ≤ 1500 rows).
pub fn diff_tokenizes(language: &str, rows: usize) -> bool {
    language != "plain" && crate::code::language(language).is_some() && rows <= DIFF_TOKENIZE_MAX_ROWS
}

/// A ready Diff's body height (contract §1.3): every row `line_height`
/// (none: ONE note of `note_height`), 2 px above and below, capped at
/// `maxLines × line_height + 4`.
pub fn diff_body_height(rows: usize, max_lines: Option<f64>, note_height: f64, g: &DiffGeometry) -> f64 {
    let content = if rows == 0 { note_height } else { rows as f64 * g.line_height };
    let cap = max_lines.filter(|m| m.is_finite() && *m >= 1.0).map(|m| m.floor() * g.line_height);
    4.0 + cap.map_or(content, |c| content.min(c))
}
