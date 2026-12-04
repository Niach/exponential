//! #EXP-2227 (fixtures/code-view.json, #EXP-2173 Phase 3): THE CODE TAB, the
//! file view, blame, Go to file and the Commits tab as genUI trees, the same
//! on every platform. Node for node web's `apps/web/src/lib/code-view.ts`
//! (the reference); the fixture's `$comment` is the spec and every case group
//! replays here comparing the WHOLE output. The platform adds its page chrome
//! (the repo title, its tab switcher) and maps the events.
//!
//! DATA = tRPC `repositories.refs / tree / blob / readme / lastCommits / log
//! / blame / files` answers as JSON (`lib/ecode/code-types.ts` shapes), kept
//! as [`Value`]s so a read passes straight through.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

runtime_fixture! { const CODE_VIEW_JSON = "code-view.json"; }

/// code-view.json as parsed once.
pub static CODE_VIEW: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(CODE_VIEW_JSON).expect("code-view.json parses"));

/// code-view.json `copy.<path>`.
pub fn copy(path: &str) -> &'static str {
    path.split('.').fold(&CODE_VIEW["copy"], |value, key| &value[key]).as_str().unwrap_or_default()
}

/// The events the trees fire (web `CODE_VIEW_EVENTS`). Context keys: `path`,
/// `kind` (dir | file | submodule), `action`; pickers, segments and menus
/// carry the control's `value`; the Tree `id` (+ `open`), the CodeBlock
/// `anchor`.
pub mod events {
    pub const REF: &str = "code-ref";
    pub const OPEN: &str = "code-open";
    pub const GOTO: &str = "code-goto";
    pub const CLONE: &str = "code-clone";
    pub const BRANCHES: &str = "code-branches";
    pub const HISTORY: &str = "code-history";
    pub const MODE: &str = "code-mode";
    pub const FILE: &str = "code-file";
    pub const COPY_PATH: &str = "code-copy-path";
    pub const SELECT: &str = "code-select";
    pub const TREE_SELECT: &str = "code-tree-select";
    pub const TREE_TOGGLE: &str = "code-tree-toggle";
    pub const COMMIT: &str = "code-commit";
    pub const MORE: &str = "code-more";
    /// Go to file's field (`query` in the payload): rank again.
    pub const GOTO_SEARCH: &str = "code-goto-search";
    /// #EXP-2236: the ref picker's field (`query` in the payload): the host
    /// asks the server (`repositories.refs {query}`) and rebuilds with
    /// `ref_matches` (a blank query = `None`).
    pub const REF_SEARCH: &str = "code-ref-search";
    /// Every event, for a host registering them.
    pub const ALL: [&str; 16] =
        [REF, OPEN, GOTO, CLONE, BRANCHES, HISTORY, MODE, FILE, COPY_PATH, SELECT, TREE_SELECT, TREE_TOGGLE, COMMIT, MORE, GOTO_SEARCH, REF_SEARCH];
}

/// Where the Code tab is: a folder, a file (code or blame) or Go to file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodeRouteKind {
    #[default]
    Tree,
    Blob,
    Blame,
    Find,
}

impl CodeRouteKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Tree => "tree",
            Self::Blob => "blob",
            Self::Blame => "blame",
            Self::Find => "find",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeRoute {
    pub kind: CodeRouteKind,
    /// A branch, a tag or a commit sha.
    pub r#ref: String,
    /// Repo-relative, no slash at either end ('' = the root).
    #[serde(default)]
    pub path: String,
    /// `L16` / `L16-L22`, `None` = none.
    #[serde(default)]
    pub selection: Option<String>,
    /// A Markdown file's Code view (GitHub's `?plain=1`); else Preview.
    #[serde(default)]
    pub plain: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeViewRepo {
    /// `acme/engine`.
    pub full_name: String,
    /// `exp://team/name` or the GitHub clone URL.
    pub clone_url: String,
}

/// Everything one Code tab screen shows (web `CodeViewInput`). A data field
/// is `None` when absent or while its name is in `pending`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CodeViewInput {
    pub repo: CodeViewRepo,
    pub route: CodeRoute,
    pub phone: bool,
    /// ISO now: blame ages.
    pub now: String,
    /// #EXP-2236: ONE page of refs with the repo's `branchCount`/`tagCount`.
    pub refs: Option<Value>,
    /// #EXP-2236: the server's answer to the ref picker's query (`None` = no
    /// query): the picker's options instead of `refs`.
    pub ref_matches: Option<Vec<Value>>,
    /// The folder shown (a `tree` route).
    pub folder: Option<Value>,
    /// The shown folder's last commits; a file's: its parent folder's.
    pub last_commits: Option<Value>,
    pub readme: Option<Value>,
    pub blob: Option<Value>,
    pub blame: Option<Value>,
    /// Every path at the commit (Go to file, the left Tree).
    pub files: Option<Value>,
    /// Open folders of the left Tree beyond the current path's ancestors.
    pub expanded: Vec<String>,
    /// Go to file's query.
    pub query: String,
    /// Total commits at the ref (`None` = unknown: the button reads History).
    pub commit_count: Option<i64>,
    /// Still loading: `refs`, `folder`, `lastCommits`, `readme`, `blob`, `blame`, `files`.
    pub pending: Vec<String>,
}

/// The screen: its title, whether the platform shows the repo tabs above it
/// and the tree.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CodeViewScreen {
    pub title: String,
    pub tabs: bool,
    pub tree: Value,
}

// ── JSON reads (JS truthiness where the reference relies on it) ──────────

fn str_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// `a || b`: a non-empty string.
fn truthy<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// `x ?? fallback`: present and not null.
fn some<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|v| !v.is_null())
}

fn num(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or_default()
}

fn array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

// ── pure rules ───────────────────────────────────────────────────────────

/// Go to file's order for `query` (web `rankGotoPaths`): whitespace dropped,
/// ASCII letters lower-cased; a path matches when the query's characters
/// appear in it in order; tier 0 the file name starts with it, 1 the name
/// contains it, 2 the path contains it, 3 in order only; then the shorter
/// path (UTF-16 code units), then code-unit order. A blank query keeps `paths`.
pub fn rank_goto_paths(paths: &[String], query: &str) -> Vec<String> {
    let q: String = query.chars().filter(|c| !matches!(c, ' ' | '\t' | '\n' | '\r')).collect::<String>().to_ascii_lowercase();
    if q.is_empty() {
        return paths.to_vec();
    }
    let qc: Vec<char> = q.chars().collect();
    let mut ranked: Vec<(usize, usize, Vec<u16>, &String)> = Vec::new();
    for path in paths {
        let lower = path.to_ascii_lowercase();
        let name = base_name(&lower);
        let tier = if name.starts_with(&q) {
            Some(0)
        } else if name.contains(&q) {
            Some(1)
        } else if lower.contains(&q) {
            Some(2)
        } else {
            let mut k = 0;
            for c in lower.chars() {
                if k < qc.len() && c == qc[k] {
                    k += 1;
                }
            }
            (k == qc.len()).then_some(3)
        };
        if let Some(tier) = tier {
            let units: Vec<u16> = path.encode_utf16().collect();
            ranked.push((tier, units.len(), units, path));
        }
    }
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    ranked.into_iter().map(|entry| entry.3.clone()).collect()
}

/// The last path segment ('' for the root).
pub fn base_name(path: &str) -> &str {
    path.rfind('/').map_or(path, |at| &path[at + 1..])
}

/// The parent folder ('' for a top-level entry or the root).
pub fn parent_path(path: &str) -> &str {
    path.rfind('/').map_or("", |at| &path[..at])
}

/// The most candidates a splat yields (its 16 shortest prefixes).
pub const CODE_SPLAT_MAX_CANDIDATES: usize = 16;

/// #EXP-2236: the ref names a URL splat may start with: every prefix ending
/// at a segment end, LONGEST first, at most the 16 shortest. Empty segments
/// drop (web `codeSplatCandidates`).
pub fn code_splat_candidates(splat: &str) -> Vec<String> {
    let parts: Vec<&str> = splat.split('/').filter(|part| !part.is_empty()).collect();
    (1..=parts.len().min(CODE_SPLAT_MAX_CANDIDATES)).rev().map(|n| parts[..n].join("/")).collect()
}

/// `ref` + `path` out of a URL splat: the LONGEST known ref that is the splat
/// or a prefix of it ending at a `/`, else the first segment. Empty segments drop.
pub fn parse_code_splat(splat: &str, ref_names: &[String]) -> (String, String) {
    let clean = splat.split('/').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("/");
    let mut best = "";
    for name in ref_names {
        if name.len() > best.len() && (clean == *name || clean.starts_with(&format!("{name}/"))) {
            best = name;
        }
    }
    if !best.is_empty() {
        let path = clean.get(best.len() + 1..).unwrap_or_default().to_string();
        return (best.to_string(), path);
    }
    match clean.find('/') {
        None => (clean, String::new()),
        Some(at) => (clean[..at].to_string(), clean[at + 1..].to_string()),
    }
}

/// `encodeURIComponent` over the UTF-8 bytes.
fn encode_uri_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The URL tail after `/t/<team>/repos/<slug>/`: `tree/<ref>[/<path>]`,
/// `blob|blame/<ref>/<path>[#L..]`, `find/<ref>`, `commits/<ref>[/<path>]`;
/// each segment percent-encoded. `kind` = a route kind id or `commits`.
pub fn code_href(kind: &str, r#ref: &str, path: &str, selection: Option<&str>) -> String {
    let enc = |value: &str| value.split('/').map(encode_uri_component).collect::<Vec<_>>().join("/");
    let tail = if !path.is_empty() && kind != "find" { format!("/{}", enc(path)) } else { String::new() };
    let hash = match selection.filter(|s| !s.is_empty()) {
        Some(selection) if kind == "blob" || kind == "blame" => format!("#{selection}"),
        _ => String::new(),
    };
    format!("{kind}/{}{tail}{hash}", enc(r#ref))
}

/// `612 B`, `1.6 KB`, `2.3 MB`: 1024-based, one decimal, `.0` dropped.
pub fn format_bytes(bytes: f64) -> String {
    if bytes < 1024.0 {
        return format!("{bytes} B");
    }
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut value = bytes / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let mut tenths = (value * 10.0).round() as i64;
    // `1023.96 KB` rounds to 1024: that is the next unit's 1.
    if tenths >= 10240 && unit < UNITS.len() - 1 {
        unit += 1;
        tenths = 10;
    }
    let (whole, rest) = (tenths / 10, tenths % 10);
    if rest == 0 { format!("{whole} {}", UNITS[unit]) } else { format!("{whole}.{rest} {}", UNITS[unit]) }
}

/// `1,284`: thousands grouped with commas.
pub fn group_thousands(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if value < 0 { format!("-{out}") } else { out }
}

/// Lines holding anything but spaces, tabs and CRs; a trailing newline
/// starts no line.
pub fn code_loc(text: &str) -> i64 {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    lines.iter().filter(|line| line.chars().any(|ch| ch != ' ' && ch != '\t' && ch != '\r')).count() as i64
}

/// A blame block's short age: `now`, `5m`, `2h`, `3d`, `3w`, `4mo`, `2y`.
pub fn short_age(at: &str, now: &str) -> String {
    let at = crate::instant::parse_instant(at).unwrap_or(0);
    let now = crate::instant::parse_instant(now).unwrap_or(0);
    let seconds = ((now - at) / 1000).max(0);
    if seconds < 60 {
        return copy("justNow").to_string();
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes}m");
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("{hours}h");
    }
    let days = hours / 24;
    if days < 7 {
        format!("{days}d")
    } else if days < 30 {
        format!("{}w", days / 7)
    } else if days < 365 {
        format!("{}mo", days / 30)
    } else {
        format!("{}y", days / 365)
    }
}

/// Markdown files get Preview: `.md`, `.markdown`, `.mdx` (any case).
pub fn is_markdown_path(path: &str) -> bool {
    let name = base_name(path).to_lowercase();
    name.ends_with(".md") || name.ends_with(".markdown") || name.ends_with(".mdx")
}

/// The short sha (7).
pub fn short_sha(sha: &str) -> String {
    sha.chars().take(7).collect()
}

/// A commit's author as shown: name, else login, else `copy.unknownAuthor`.
pub fn commit_author(commit: &Value) -> String {
    truthy(commit, "authorName").or_else(|| truthy(commit, "authorLogin")).unwrap_or_else(|| copy("unknownAuthor")).to_string()
}

fn lines_word(n: i64) -> &'static str {
    if n == 1 { copy("line") } else { copy("lines") }
}

/// The file bar's info (`blobInfo`).
pub fn blob_info(blob: &Value) -> String {
    let size = format_bytes(num(blob, "size"));
    match str_of(blob, "kind") {
        "text" => {
            let lines = num(blob, "lines") as i64;
            format!(
                "{} {} ({} {}) · {size}",
                group_thousands(lines),
                lines_word(lines),
                group_thousands(code_loc(str_of(blob, "text"))),
                copy("loc")
            )
        }
        "too_large" => match blob.get("lines").and_then(Value::as_f64) {
            None => size,
            Some(lines) => format!("{} {} · {size}", group_thousands(lines as i64), lines_word(lines as i64)),
        },
        "lfs" => format!("{} · {}", copy("lfs"), format_bytes(num(blob, "lfsSize"))),
        _ => size,
    }
}

/// One day group of a log (`commitDays`).
#[derive(Clone, Debug, PartialEq)]
pub struct CommitDay<'a> {
    pub id: String,
    pub title: String,
    pub commits: Vec<&'a Value>,
}

/// Day groups of a log, newest first as given: `Commits on Nov 29, 2026` in
/// the viewer's offset.
pub fn commit_days(commits: &[Value], utc_offset_minutes: i64) -> Vec<CommitDay<'_>> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    use chrono::Datelike as _;
    let mut groups: Vec<CommitDay> = Vec::new();
    for commit in commits {
        let ms = crate::instant::parse_instant(str_of(commit, "authoredAt")).unwrap_or(0);
        let local = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms + utc_offset_minutes * 60_000).unwrap_or_default();
        let (y, m, d) = (local.year(), local.month0() as usize, local.day());
        let id = format!("{y}-{:02}-{d:02}", m + 1);
        match groups.last_mut() {
            Some(last) if last.id == id => last.commits.push(commit),
            _ => groups.push(CommitDay { id, title: copy("commitsOn").replace("{date}", &format!("{} {d}, {y}", MONTHS[m])), commits: vec![commit] }),
        }
    }
    groups
}

/// The default tab once refs are known: Code when a commit exists.
pub fn code_has_commits(refs: Option<&Value>) -> Option<bool> {
    refs.map(|refs| !array(refs, "refs").is_empty())
}

// ── nodes ────────────────────────────────────────────────────────────────

fn vstack(id: &str, children: Vec<Value>, gap: &str, style: Option<Value>) -> Value {
    let mut node = json!({"id": id, "component": "Stack", "props": {"direction": "vertical", "gap": gap, "align": "stretch"}});
    if let Some(style) = style {
        node["style"] = style;
    }
    node["children"] = Value::Array(children);
    node
}

fn hstack(id: &str, children: Vec<Value>, gap: &str) -> Value {
    json!({"id": id, "component": "Stack", "props": {"direction": "horizontal", "gap": gap, "align": "center"}, "children": children})
}

fn relative(value: &str) -> Value {
    json!({"@call": "formatRelativeTime", "args": {"value": value}})
}

fn event(name: &str, context: Option<Value>) -> Value {
    match context {
        Some(context) => json!({"event": {"name": name, "context": context}}),
        None => json!({"event": {"name": name}}),
    }
}

fn skeleton(id: &str, rows: i64) -> Value {
    json!({"id": id, "component": "Skeleton", "props": {"rows": rows}})
}

fn pending(input: &CodeViewInput, key: &str) -> bool {
    input.pending.iter().any(|name| name == key)
}

fn avatar(id: &str, commit: &Value, author: &str) -> Value {
    let mut props = Map::new();
    props.insert("name".into(), json!(author));
    if let Some(src) = truthy(commit, "authorAvatarUrl") {
        props.insert("src".into(), json!(src));
    }
    props.insert("seed".into(), some(commit, "authorEmail").cloned().unwrap_or_else(|| json!(author)));
    props.insert("size".into(), json!("sm"));
    json!({"id": id, "component": "Avatar", "props": props})
}

fn author_line(commit: &Value, author: &str) -> Value {
    json!({"@call": "fill", "args": {"template": "{author} · {age}", "params": {"author": author, "age": relative(str_of(commit, "authoredAt"))}}})
}

/// A full or abbreviated commit sha (7 to 64 hex digits).
fn sha_like(value: &str) -> bool {
    (7..=64).contains(&value.len()) && value.chars().all(|c| c.is_ascii_hexdigit())
}

/// The ref picker: the first page of branches then tags (`refs` order), or
/// the server's matches while a query is typed (`ref_matches`); the current
/// ref added first when not among them (its kind when known, a sha short
/// with `hash`, else a branch). Typing fires `code-ref-search`.
fn ref_select(input: &CodeViewInput, variant: &str) -> Value {
    let known = input.refs.as_ref().map(|refs| array(refs, "refs")).unwrap_or_default();
    let shown: Vec<Value> = input.ref_matches.clone().unwrap_or_else(|| known.to_vec());
    let option = |r: &Value| json!({"label": str_of(r, "name"), "value": str_of(r, "name"), "icon": if str_of(r, "kind") == "tag" { "tag" } else { "git-branch" }});
    let mut options: Vec<Value> = shown.iter().map(option).collect();
    let current = &input.route.r#ref;
    if !shown.iter().any(|r| str_of(r, "name") == current) {
        let named = known.iter().find(|r| str_of(r, "name") == current).or_else(|| input.ref_matches.as_ref().and_then(|m| m.iter().find(|r| str_of(r, "name") == current)));
        let first = match named {
            Some(r) => option(r),
            None if sha_like(current) => json!({"label": short_sha(current), "value": current, "icon": "hash"}),
            None => json!({"label": current, "value": current, "icon": "git-branch"}),
        };
        options.insert(0, first);
    }
    json!({
        "id": "code-ref",
        "component": "Select",
        "props": {"name": "ref", "options": options, "value": current, "triggerVariant": variant, "triggerIcon": true, "searchable": true},
        "on": {"change": event(events::REF, None), "search": event(events::REF_SEARCH, None)},
    })
}

fn clone_menu(input: &CodeViewInput, phone: bool) -> Value {
    let button = json!({"id": "code-clone.button", "component": "Button", "props": {"label": copy("clone"), "icon": "code", "size": "sm"}});
    if phone {
        let mut node = button;
        node["id"] = json!("code-clone");
        node["on"] = json!({"press": event(events::CLONE, None)});
        return node;
    }
    json!({
        "id": "code-clone",
        "component": "Menu",
        "props": {"label": copy("clone"), "icon": "code", "items": [{"label": copy("copyClone").replace("{url}", &input.repo.clone_url), "value": "copy", "icon": "copy"}]},
        "on": {"select": event(events::CLONE, None)},
        "children": [button],
    })
}

/// Wide root and Go to file: the ref picker, branch and tag counts; Go to file
/// and Clone at the end. Phones: the picker, then search and Clone.
fn repo_toolbar(input: &CodeViewInput) -> Value {
    if input.phone {
        let goto = json!({"id": "code-goto", "component": "Button", "props": {"icon": "search", "variant": "outline", "size": "icon"}, "on": {"press": event(events::GOTO, None)}});
        return json!({
            "id": "code-toolbar",
            "component": "Toolbar",
            "children": [ref_select(input, "pill")],
            "slots": {"trailing": hstack("code-toolbar.end", vec![goto, clone_menu(input, true)], "xs")},
        });
    }
    // #EXP-2236: the repo's counts (GraphQL `totalCount`), never the page's.
    let branches = input.refs.as_ref().and_then(|refs| refs["branchCount"].as_i64()).unwrap_or(0);
    let tags = input.refs.as_ref().and_then(|refs| refs["tagCount"].as_i64()).unwrap_or(0);
    let count = |id: &str, n: i64, one: &str, many: &str, icon: &str, kind: &str| {
        json!({
            "id": id,
            "component": "Button",
            "props": {"label": format!("{} {}", group_thousands(n), if n == 1 { one } else { many }), "icon": icon, "variant": "ghost", "size": "sm"},
            "on": {"press": event(events::BRANCHES, Some(json!({"kind": kind})))},
        })
    };
    let goto = json!({"id": "code-goto", "component": "Button", "props": {"label": copy("goToFile"), "icon": "search", "variant": "outline", "size": "sm"}, "on": {"press": event(events::GOTO, None)}});
    json!({
        "id": "code-toolbar",
        "component": "Toolbar",
        "children": [
            ref_select(input, "button"),
            count("code-branches", branches, copy("branch"), copy("branches"), "git-branch", "branch"),
            count("code-tags", tags, copy("tag"), copy("tags"), "tag", "tag"),
        ],
        "slots": {"trailing": hstack("code-toolbar.end", vec![goto, clone_menu(input, false)], "sm")},
    })
}

/// The commit Row card: avatar, message, `author · age`; wide trails the
/// short sha and History (`N commits` on the root when known); phones an icon
/// History button. No commit: a Skeleton while `lastCommits` loads, else
/// none (the caller leaves it out).
fn commit_row(input: &CodeViewInput, commit: Option<&Value>, path: &str, count_label: bool) -> Option<Value> {
    let id = "code-commit";
    let Some(commit) = commit else { return pending(input, "lastCommits").then(|| skeleton(id, 1)) };
    let label = match input.commit_count {
        Some(n) if count_label => format!("{} {}", group_thousands(n), if n == 1 { copy("commit") } else { copy("commits") }),
        _ => copy("history").to_string(),
    };
    let press = json!({"press": event(events::HISTORY, Some(json!({"path": path})))});
    let history = if input.phone {
        json!({"id": format!("{id}.history"), "component": "Button", "props": {"icon": "history", "variant": "ghost", "size": "icon"}, "on": press})
    } else {
        json!({"id": format!("{id}.history"), "component": "Button", "props": {"label": label, "icon": "history", "variant": "ghost", "size": "sm"}, "on": press})
    };
    let trailing = if input.phone {
        history
    } else {
        hstack(
            &format!("{id}.trailing"),
            vec![json!({"id": format!("{id}.sha"), "component": "Text", "props": {"text": short_sha(str_of(commit, "sha")), "variant": "code"}}), history],
            "sm",
        )
    };
    let author = commit_author(commit);
    Some(json!({
        "id": id,
        "component": "Row",
        "props": {"title": str_of(commit, "message"), "subtitle": author_line(commit, &author), "surface": "card"},
        "slots": {"leading": avatar(&format!("{id}.avatar"), commit, &author), "trailing": trailing},
    }))
}

struct EntryRow {
    id: String,
    name: String,
    kind: &'static str,
    icon: &'static str,
    message: String,
    age: Option<String>,
}

impl EntryRow {
    fn to_value(&self) -> Value {
        json!({"id": self.id, "name": self.name, "kind": self.kind, "icon": self.icon, "message": self.message, "age": self.age})
    }
}

/// The folder's entries (as `tree` gives them) with their last commits.
fn entry_rows(input: &CodeViewInput, folder: &Value) -> Vec<EntryRow> {
    let last = input.last_commits.as_ref().filter(|last| str_of(last, "path") == str_of(folder, "path")).and_then(|last| last.get("entries"));
    array(folder, "entries")
        .iter()
        .map(|entry| {
            let name = str_of(entry, "name");
            let commit = last.and_then(|last| some(last, name));
            let kind = str_of(entry, "kind");
            EntryRow {
                id: str_of(entry, "path").to_string(),
                name: name.to_string(),
                kind: match kind {
                    "dir" => "dir",
                    "submodule" => "submodule",
                    _ => "file",
                },
                icon: match kind {
                    "dir" => "folder",
                    "submodule" => "package",
                    "symlink" => "link",
                    _ => "file",
                },
                message: commit.map(|c| str_of(c, "message").to_string()).unwrap_or_default(),
                age: commit.map(|c| str_of(c, "authoredAt").to_string()),
            }
        })
        .collect()
}

/// Wide: the file Table (no header, plain names, whole rows pressable).
fn file_table(input: &CodeViewInput, folder: &Value) -> Value {
    let mut rows: Vec<Value> = entry_rows(input, folder).iter().map(EntryRow::to_value).collect();
    let path = str_of(folder, "path");
    if !path.is_empty() {
        rows.insert(0, json!({"id": parent_path(path), "name": "..", "kind": "dir", "icon": "folder", "message": "", "age": null}));
    }
    json!({
        "id": "code-files",
        "component": "Table",
        "props": {
            "columns": [
                {"key": "name", "label": copy("columns.name"), "type": "slot", "slot": "name"},
                {"key": "message", "label": copy("columns.message"), "truncate": true},
                {"key": "age", "label": copy("columns.age"), "type": "relativeTime", "align": "end", "width": 140},
            ],
            "rows": rows,
            "header": false,
            "density": "compact",
        },
        "slots": {"name": hstack("code-files.name", vec![
            json!({"id": "code-files.icon", "component": "Icon", "props": {"name": {"@path": "icon"}, "size": "sm", "tone": "neutral"}}),
            json!({"id": "code-files.label", "component": "Text", "props": {"text": {"@path": "name"}}}),
        ], "sm")},
        "on": {"rowPress": event(events::OPEN, Some(json!({"path": {"@path": "id"}, "kind": {"@path": "kind"}})))},
    })
}

/// Phones: Rows that drill down (folders chevron).
fn file_list(input: &CodeViewInput, folder: &Value) -> Value {
    let children: Vec<Value> = entry_rows(input, folder)
        .into_iter()
        .map(|row| {
            let mut props = Map::new();
            props.insert("title".into(), json!(row.name));
            props.insert("icon".into(), json!(row.icon));
            if let Some(age) = row.age.as_deref().filter(|age| !age.is_empty()) {
                props.insert("meta".into(), relative(age));
            }
            props.insert("chevron".into(), json!(if row.kind == "dir" { "right" } else { "none" }));
            props.insert("pressable".into(), json!(true));
            json!({
                "id": format!("code-files.{}", row.id),
                "component": "Row",
                "props": props,
                "on": {"press": event(events::OPEN, Some(json!({"path": row.id, "kind": row.kind})))},
            })
        })
        .collect();
    json!({"id": "code-files", "component": "List", "props": {"divided": true}, "children": children})
}

/// README of a folder: a Card titled with its name over the Markdown.
fn readme_card(input: &CodeViewInput) -> Option<Value> {
    if pending(input, "readme") {
        return Some(skeleton("code-readme", 4));
    }
    let readme = input.readme.as_ref().filter(|readme| str_of(readme, "kind") == "text")?;
    Some(json!({
        "id": "code-readme",
        "component": "Card",
        "props": {"title": base_name(str_of(readme, "path"))},
        "children": [{"id": "code-readme.text", "component": "Markdown", "props": {"text": str_of(readme, "text")}}],
    }))
}

/// The left Tree's items from `files`: the root's entries, an open folder's
/// children nested; a closed folder `hasChildren`. Folders first, then files,
/// each in code-point order.
pub fn code_tree_items(paths: &[String], open: &BTreeSet<String>) -> Vec<Value> {
    #[derive(Default)]
    struct Dir {
        dirs: BTreeMap<String, Dir>,
        files: Vec<String>,
    }
    let mut root = Dir::default();
    for path in paths {
        let parts: Vec<&str> = path.split('/').collect();
        let mut dir = &mut root;
        for part in &parts[..parts.len() - 1] {
            dir = dir.dirs.entry((*part).to_string()).or_default();
        }
        dir.files.push(parts[parts.len() - 1].to_string());
    }
    fn build(dir: &Dir, prefix: &str, open: &BTreeSet<String>) -> Vec<Value> {
        let mut out = Vec::new();
        let id_of = |name: &str| if prefix.is_empty() { name.to_string() } else { format!("{prefix}/{name}") };
        for (name, child) in &dir.dirs {
            let id = id_of(name);
            let mut node = json!({"id": id, "title": name, "icon": "folder"});
            if open.contains(&id) {
                node["children"] = Value::Array(build(child, &id, open));
            } else {
                node["hasChildren"] = json!(true);
            }
            out.push(node);
        }
        let mut files = dir.files.clone();
        files.sort();
        for name in files {
            out.push(json!({"id": id_of(&name), "title": name, "icon": "file"}));
        }
        out
    }
    build(&root, "", open)
}

/// The open folders: every ancestor of `path` (the folder itself on a `tree`
/// route) plus `expanded`, sorted.
pub fn code_tree_open(route: &CodeRoute, expanded: &[String]) -> BTreeSet<String> {
    let mut open: BTreeSet<String> = expanded.iter().cloned().collect();
    let parts: Vec<&str> = if route.path.is_empty() { Vec::new() } else { route.path.split('/').collect() };
    let up_to = if route.kind == CodeRouteKind::Tree { parts.len() } else { parts.len().saturating_sub(1) };
    for i in 1..=up_to {
        open.insert(parts[..i].join("/"));
    }
    open
}

fn file_paths(files: &Value) -> Vec<String> {
    array(files, "paths").iter().filter_map(Value::as_str).map(str::to_string).collect()
}

/// Wide folder and file: the left pane (ref, Go to file, Tree).
fn left_pane(input: &CodeViewInput) -> Value {
    let id = "code-pane";
    let open = code_tree_open(&input.route, &input.expanded);
    let tree = match input.files.as_ref().filter(|_| !pending(input, "files")) {
        None => skeleton(&format!("{id}.tree"), 8),
        Some(files) => json!({
            "id": format!("{id}.tree"),
            "component": "Tree",
            "props": {"label": copy("files"), "items": code_tree_items(&file_paths(files), &open), "expanded": open.iter().collect::<Vec<_>>(), "value": input.route.path},
            "on": {
                "select": event(events::TREE_SELECT, None),
                "toggle": event(events::TREE_TOGGLE, None),
                "load": event(events::TREE_TOGGLE, None),
            },
        }),
    };
    vstack(
        id,
        vec![
            hstack(
                &format!("{id}.head"),
                vec![
                    json!({"id": format!("{id}.ref"), "component": "Box", "style": {"flexGrow": 1, "minWidth": 0}, "children": [ref_select(input, "field")]}),
                    json!({"id": format!("{id}.search"), "component": "Button", "props": {"icon": "search", "variant": "outline", "size": "icon"}, "on": {"press": event(events::GOTO, None)}}),
                ],
                "sm",
            ),
            json!({
                "id": format!("{id}.goto"),
                "component": "Input",
                "props": {"label": copy("goToFile"), "name": "goto", "placeholder": copy("goToFile"), "variant": "box", "size": "sm"},
                "on": {"focus": event(events::GOTO, None)},
            }),
            tree,
        ],
        "sm",
        Some(json!({"width": 260, "flexShrink": 0})),
    )
}

fn split(left: Value, right: Vec<Value>) -> Value {
    json!({
        "id": "code-split",
        "component": "Stack",
        "props": {"direction": "horizontal", "gap": "lg", "align": "start"},
        "children": [left, vstack("code-main", right, "md", Some(json!({"flexGrow": 1, "minWidth": 0})))],
    })
}

/// Wide: Breadcrumb (repo name, then each segment) + copy path.
fn crumbs(input: &CodeViewInput) -> Value {
    let path = &input.route.path;
    let parts: Vec<&str> = if path.is_empty() { Vec::new() } else { path.split('/').collect() };
    let mut items = vec![json!({"label": base_name(&input.repo.full_name), "value": ""})];
    for (i, label) in parts.iter().enumerate() {
        items.push(json!({"label": label, "value": parts[..=i].join("/")}));
    }
    hstack(
        "code-crumbs",
        vec![
            json!({"id": "code-crumbs.path", "component": "Breadcrumb", "props": {"items": items}, "on": {"select": event(events::OPEN, Some(json!({"kind": "dir"})))}}),
            json!({"id": "code-crumbs.copy", "component": "Button", "props": {"icon": "copy", "variant": "ghost", "size": "icon-xs"}, "on": {"press": event(events::COPY_PATH, Some(json!({"path": path})))}}),
        ],
        "xs",
    )
}

/// Phones: the muted location line.
fn phone_caption(text: &str) -> Value {
    json!({"id": "code-caption", "component": "Text", "props": {"text": text, "variant": "muted"}})
}

fn not_found() -> Value {
    json!({"id": "code-missing", "component": "EmptyState", "props": {"icon": "file", "title": copy("notFound"), "size": "list"}})
}

/// A folder's last commit: the folder's own, else none yet.
fn folder_commit<'a>(input: &'a CodeViewInput, path: &str) -> Option<&'a Value> {
    input.last_commits.as_ref().filter(|last| str_of(last, "path") == path).and_then(|last| some(last, "folder"))
}

/// A file's last commit: its entry in the parent folder's last commits.
fn file_commit(input: &CodeViewInput) -> Option<&Value> {
    let parent = parent_path(&input.route.path);
    let last = input.last_commits.as_ref().filter(|last| str_of(last, "path") == parent)?;
    last.get("entries").and_then(|entries| some(entries, base_name(&input.route.path)))
}

/// The modes of a file: Code | Blame, Markdown Preview | Code | Blame; the
/// current one.
pub fn file_modes(route: &CodeRoute) -> (Vec<(&'static str, &'static str)>, &'static str) {
    let markdown = is_markdown_path(&route.path);
    let mut items = Vec::new();
    if markdown {
        items.push((copy("preview"), "preview"));
    }
    items.push((copy("code"), "code"));
    items.push((copy("blame"), "blame"));
    let value = if route.kind == CodeRouteKind::Blame {
        "blame"
    } else if markdown && !route.plain {
        "preview"
    } else {
        "code"
    };
    (items, value)
}

fn mode_segments(input: &CodeViewInput) -> Value {
    let (items, value) = file_modes(&input.route);
    let items: Vec<Value> = items.into_iter().map(|(label, value)| json!({"label": label, "value": value})).collect();
    json!({"id": "code-mode", "component": "Segmented", "props": {"items": items, "value": value, "size": "sm"}, "on": {"change": event(events::MODE, None)}})
}

/// The file's content node by blob kind and mode.
fn file_content(input: &CodeViewInput, blob: &Value) -> Value {
    let id = "code-content";
    let state_box = |icon: &str, title: &str, description: String, action: &str, act: &str| {
        json!({
            "id": id,
            "component": "Card",
            "children": [{
                "id": format!("{id}.state"),
                "component": "EmptyState",
                "props": {"icon": icon, "title": title, "description": description, "actionLabel": action, "size": "page"},
                "on": {"press": event(events::FILE, Some(json!({"action": act})))},
            }],
        })
    };
    match str_of(blob, "kind") {
        "image" => json!({
            "id": id,
            "component": "Card",
            "children": [{"id": format!("{id}.image"), "component": "Image", "props": {"src": str_of(blob, "rawUrl"), "alt": base_name(str_of(blob, "path")), "fit": "contain"}, "style": {"maxHeight": 640}}],
        }),
        "binary" => state_box("file", copy("binary"), format_bytes(num(blob, "size")), copy("download"), "download"),
        "lfs" => state_box("file", copy("lfs"), format_bytes(num(blob, "lfsSize")), copy("download"), "download"),
        "too_large" => state_box("file", copy("tooLarge"), format_bytes(num(blob, "size")), copy("viewRaw"), "raw"),
        "text" => {
            let (_, mode) = file_modes(&input.route);
            if mode == "preview" {
                let markdown = json!({"id": format!("{id}.markdown"), "component": "Markdown", "props": {"text": str_of(blob, "text")}});
                if input.phone {
                    let mut node = markdown;
                    node["id"] = json!(id);
                    return node;
                }
                return json!({"id": id, "component": "Card", "children": [markdown]});
            }
            let mut props = json!({"code": str_of(blob, "text"), "title": str_of(blob, "path"), "header": false, "lineNumbers": true, "anchors": true, "copyable": false});
            let on = json!({"select": event(events::SELECT, None)});
            if mode == "blame" {
                if pending(input, "blame") {
                    return skeleton(id, 12);
                }
                if let Some(blame) = &input.blame {
                    let entries: Vec<Value> = array(blame, "ranges")
                        .iter()
                        .map(|range| {
                            let commit = &range["commit"];
                            let author = commit_author(commit);
                            json!({
                                "start": range["startLine"],
                                "author": author,
                                "age": short_age(str_of(commit, "authoredAt"), &input.now),
                                "message": str_of(commit, "message"),
                                "commit": short_sha(str_of(commit, "sha")),
                                "seed": some(commit, "authorEmail").cloned().unwrap_or_else(|| json!(author)),
                            })
                        })
                        .collect();
                    props["gutter"] = json!("blame");
                    props["blame"] = Value::Array(entries);
                }
            }
            if let Some(selection) = input.route.selection.as_deref().filter(|s| !s.is_empty()) {
                props["selection"] = json!(selection);
            }
            json!({"id": id, "component": "CodeBlock", "props": props, "on": on})
        }
        _ => state_box("file", copy("binary"), format_bytes(num(blob, "size")), copy("download"), "download"),
    }
}

/// Only text files switch modes.
fn mode_segments_for(input: &CodeViewInput, blob: &Value) -> Vec<Value> {
    if str_of(blob, "kind") == "text" { vec![mode_segments(input)] } else { Vec::new() }
}

/// Wide file bar: modes, info; Raw, Copy (text), Download.
fn file_bar(input: &CodeViewInput, blob: &Value) -> Value {
    let action = |id: &str, act: &str, props: Value| json!({"id": id, "component": "Button", "props": props, "on": {"press": event(events::FILE, Some(json!({"action": act})))}});
    let mut end = vec![action("code-bar.raw", "raw", json!({"label": copy("raw"), "variant": "outline", "size": "sm"}))];
    if str_of(blob, "kind") == "text" {
        end.push(action("code-bar.copy", "copy", json!({"icon": "copy", "variant": "ghost", "size": "icon"})));
    }
    end.push(action("code-bar.download", "download", json!({"icon": "download", "variant": "ghost", "size": "icon"})));
    let mut children = mode_segments_for(input, blob);
    children.push(json!({"id": "code-bar.info", "component": "Text", "props": {"text": blob_info(blob), "variant": "muted"}}));
    json!({"id": "code-bar", "component": "Toolbar", "children": children, "slots": {"trailing": hstack("code-bar.end", end, "xs")}})
}

/// Phones: the ⋯ menu (Raw, Copy, Download, Copy link to lines, History).
fn phone_menu(input: &CodeViewInput, blob: &Value) -> Value {
    let mut items = vec![json!({"label": copy("raw"), "value": "raw", "icon": "file-text"})];
    if str_of(blob, "kind") == "text" {
        items.push(json!({"label": copy("copy"), "value": "copy", "icon": "copy"}));
    }
    items.push(json!({"label": copy("download"), "value": "download", "icon": "download"}));
    let link = match input.route.selection.as_deref().filter(|s| !s.is_empty()) {
        Some(lines) => copy("copyLinkTo").replace("{lines}", lines),
        None => copy("copyLink").to_string(),
    };
    items.push(json!({"label": link, "value": "link", "icon": "link"}));
    items.push(json!({"label": copy("history"), "value": "history", "icon": "history"}));
    json!({
        "id": "code-menu",
        "component": "Menu",
        "props": {"label": copy("more"), "icon": "ellipsis", "items": items},
        "on": {"select": event(events::FILE, None)},
        "children": [{"id": "code-menu.button", "component": "Button", "props": {"icon": "ellipsis", "variant": "ghost", "size": "icon"}}],
    })
}

// ── screens ──────────────────────────────────────────────────────────────

fn empty_repo(input: &CodeViewInput) -> CodeViewScreen {
    CodeViewScreen {
        title: input.repo.full_name.clone(),
        tabs: true,
        tree: json!({
            "id": "code-empty",
            "component": "EmptyState",
            "props": {"icon": "code", "title": copy("empty"), "description": copy("emptyHint").replace("{url}", &input.repo.clone_url), "actionLabel": copy("copyCloneUrl"), "size": "page"},
            "on": {"press": event(events::CLONE, Some(json!({"value": "copy"})))},
        }),
    }
}

fn folder_screen(input: &CodeViewInput) -> CodeViewScreen {
    let path = input.route.path.as_str();
    let root = path.is_empty();
    let folder = input.folder.as_ref();
    let mut body: Vec<Value> = Vec::new();
    if pending(input, "folder") {
        body.push(skeleton("code-files", 8));
    } else if folder.is_none() {
        body.push(not_found());
    }
    if input.phone {
        if root {
            body.insert(0, repo_toolbar(input));
        } else {
            let mut parts = vec![base_name(&input.repo.full_name)];
            parts.extend(path.split('/'));
            body.insert(0, phone_caption(&parts.join(" / ")));
        }
        if let Some(folder) = folder {
            body.extend(commit_row(input, folder_commit(input, path), path, root));
            body.push(file_list(input, folder));
            body.extend(readme_card(input));
        }
        let title = if root { input.repo.full_name.clone() } else { base_name(path).to_string() };
        return CodeViewScreen { title, tabs: root, tree: vstack("code", body, "md", None) };
    }
    if let Some(folder) = folder {
        let mut listing: Vec<Value> = commit_row(input, folder_commit(input, path), path, root).into_iter().collect();
        listing.push(file_table(input, folder));
        body.push(vstack("code-listing", listing, "none", None));
        body.extend(readme_card(input));
    }
    if root {
        let mut children = vec![repo_toolbar(input)];
        children.extend(body);
        return CodeViewScreen { title: input.repo.full_name.clone(), tabs: true, tree: vstack("code", children, "md", None) };
    }
    let mut right = vec![crumbs(input)];
    right.extend(body);
    CodeViewScreen { title: input.repo.full_name.clone(), tabs: true, tree: vstack("code", vec![split(left_pane(input), right)], "md", None) }
}

fn file_screen(input: &CodeViewInput) -> CodeViewScreen {
    let path = input.route.path.as_str();
    let blob = input.blob.as_ref();
    if input.phone {
        let mut body = Vec::new();
        let where_ = if parent_path(path).is_empty() { base_name(&input.repo.full_name) } else { parent_path(path) };
        if pending(input, "blob") {
            body.push(phone_caption(where_));
            body.push(skeleton("code-content", 12));
        } else if let Some(blob) = blob {
            body.push(phone_caption(&format!("{where_} · {}", blob_info(blob))));
            body.push(json!({"id": "code-bar", "component": "Toolbar", "children": mode_segments_for(input, blob), "slots": {"trailing": phone_menu(input, blob)}}));
            body.push(file_content(input, blob));
        } else {
            body.push(not_found());
        }
        return CodeViewScreen { title: base_name(path).to_string(), tabs: false, tree: vstack("code", body, "md", None) };
    }
    let commit = if blob.is_some() || pending(input, "blob") {
        commit_row(input, if pending(input, "lastCommits") { None } else { file_commit(input) }, path, false)
    } else {
        None
    };
    let mut right = vec![crumbs(input)];
    right.extend(commit);
    if pending(input, "blob") {
        right.push(skeleton("code-content", 12));
    } else if let Some(blob) = blob {
        right.push(vstack("code-file", vec![file_bar(input, blob), file_content(input, blob)], "sm", None));
    } else {
        right.push(not_found());
    }
    CodeViewScreen { title: input.repo.full_name.clone(), tabs: true, tree: vstack("code", vec![split(left_pane(input), right)], "md", None) }
}

fn find_screen(input: &CodeViewInput) -> CodeViewScreen {
    let files = input.files.as_ref();
    let list = match files.filter(|_| !pending(input, "files")) {
        None => skeleton("code-find.list", 8),
        Some(files) => {
            // The host ranks (`on.search`): the best match first and picked.
            let paths: Vec<String> = file_paths(files).into_iter().map(|path| path.to_string()).collect();
            let ranked = rank_goto_paths(&paths, &input.query);
            let items: Vec<Value> = ranked.iter().map(|path| json!({"label": path, "value": path, "icon": "file"})).collect();
            let mut props = serde_json::Map::new();
            props.insert("items".into(), Value::Array(items));
            if !input.query.trim().is_empty() {
                if let Some(first) = ranked.first() {
                    props.insert("value".into(), json!(first));
                }
            }
            props.insert("placeholder".into(), json!(copy("goToFile")));
            props.insert("maxRows".into(), json!(12));
            props.insert("showCount".into(), json!(true));
            json!({
                "id": "code-find.list",
                "component": "SearchList",
                "props": Value::Object(props),
                "on": {"select": event(events::OPEN, Some(json!({"kind": "file"}))), "search": event(events::GOTO_SEARCH, None)},
            })
        }
    };
    if input.phone {
        let mut node = list;
        node["id"] = json!("code-find");
        return CodeViewScreen { title: copy("goToFile").to_string(), tabs: false, tree: vstack("code", vec![node], "md", None) };
    }
    let count = files.map(|files| {
        let n = array(files, "paths").len() as i64;
        format!("{} {}", group_thousands(n), if n == 1 { copy("file") } else { copy("filesCount") })
    });
    let description = match count {
        Some(count) => format!("{} · {count}", input.route.r#ref),
        None => input.route.r#ref.clone(),
    };
    CodeViewScreen {
        title: input.repo.full_name.clone(),
        tabs: true,
        tree: vstack(
            "code",
            vec![
                repo_toolbar(input),
                json!({"id": "code-find", "component": "Card", "props": {"title": copy("goToFile"), "description": description}, "children": [list]}),
            ],
            "md",
            None,
        ),
    }
}

/// THE Code tab screen for a route (code-view.json `cases`).
pub fn code_view_screen(input: &CodeViewInput) -> CodeViewScreen {
    if pending(input, "refs") {
        return CodeViewScreen { title: input.repo.full_name.clone(), tabs: true, tree: skeleton("code", 8) };
    }
    if input.refs.as_ref().is_some_and(|refs| array(refs, "refs").is_empty()) {
        return empty_repo(input);
    }
    match input.route.kind {
        CodeRouteKind::Find => find_screen(input),
        CodeRouteKind::Blob | CodeRouteKind::Blame => file_screen(input),
        CodeRouteKind::Tree => folder_screen(input),
    }
}

// ── Commits tab ──────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CodeCommitsInput {
    pub repo: CodeViewRepo,
    pub r#ref: String,
    /// History of a path ('' = the whole ref).
    pub path: String,
    pub phone: bool,
    pub utc_offset_minutes: i64,
    pub refs: Option<Value>,
    /// The ref picker's server matches (`None` = no query).
    pub ref_matches: Option<Vec<Value>>,
    pub log: Option<Value>,
    /// More pages are loading.
    pub loading_more: bool,
    pub pending: Vec<String>,
}

/// The Commits tab (History): the ref picker (and the path), then the commits
/// as day Sections; `Load more` while `next` (code-view.json `commitsCases`).
pub fn code_commits_tree(input: &CodeCommitsInput) -> Value {
    let as_view = CodeViewInput {
        repo: input.repo.clone(),
        route: CodeRoute { kind: CodeRouteKind::Tree, r#ref: input.r#ref.clone(), path: input.path.clone(), selection: None, plain: false },
        phone: input.phone,
        refs: input.refs.clone(),
        ref_matches: input.ref_matches.clone(),
        ..Default::default()
    };
    let mut head = vec![ref_select(&as_view, if input.phone { "pill" } else { "button" })];
    if !input.path.is_empty() {
        head.push(json!({"id": "commits-path", "component": "Text", "props": {"text": copy("historyFor").replace("{path}", &input.path), "variant": "muted"}}));
    }
    let toolbar = json!({"id": "commits-toolbar", "component": "Toolbar", "children": head});
    let waiting = input.pending.iter().any(|name| name == "refs" || name == "log");
    let log = match input.log.as_ref() {
        Some(log) if !waiting => log,
        _ => return vstack("commits", vec![toolbar, skeleton("commits-list", 8)], "md", None),
    };
    let commits = array(log, "commits");
    if commits.is_empty() {
        return vstack(
            "commits",
            vec![toolbar, json!({"id": "commits-list", "component": "EmptyState", "props": {"icon": "history", "title": copy("noCommits"), "size": "list"}})],
            "md",
            None,
        );
    }
    let sections: Vec<Value> = commit_days(commits, input.utc_offset_minutes)
        .into_iter()
        .map(|day| {
            let rows: Vec<Value> = day
                .commits
                .iter()
                .map(|commit| {
                    let author = commit_author(commit);
                    let sha = str_of(commit, "sha");
                    let id = format!("commits-row.{sha}");
                    let mut props = json!({"title": str_of(commit, "message"), "subtitle": author_line(commit, &author)});
                    if !input.phone {
                        props["meta"] = json!(short_sha(sha));
                    }
                    props["pressable"] = json!(true);
                    json!({
                        "id": id,
                        "component": "Row",
                        "props": props,
                        "slots": {"leading": avatar(&format!("{id}.avatar"), commit, &author)},
                        "on": {"press": event(events::COMMIT, Some(json!({"sha": sha})))},
                    })
                })
                .collect();
            json!({"id": format!("commits-day.{}", day.id), "component": "Section", "props": {"title": day.title}, "children": rows})
        })
        .collect();
    let mut children = vec![toolbar, vstack("commits-list", sections, "lg", None)];
    if some(log, "next").is_some() {
        children.push(json!({
            "id": "commits-more",
            "component": "Button",
            "props": {"label": copy("loadMore"), "variant": "outline", "loading": input.loading_more},
            "on": {"press": event(events::MORE, None)},
        }));
    }
    vstack("commits", children, "md", None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The FULL file (its cases): `CODE_VIEW` may be the slim copy (#EXP-2444).
    fn fixture() -> &'static Value {
        static FULL: LazyLock<Value> = LazyLock::new(|| {
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/code-view.json")).expect("code-view.json parses")
        });
        &FULL
    }

    fn normalized(value: &Value) -> Value {
        match value {
            Value::Number(number) => json!(number.as_f64().unwrap_or_default()),
            Value::Array(items) => Value::Array(items.iter().map(normalized).collect()),
            Value::Object(map) => Value::Object(map.iter().map(|(key, value)| (key.clone(), normalized(value))).collect()),
            other => other.clone(),
        }
    }

    /// The first difference (a missing key and a present one differ: the
    /// comparison is strict on keys, unlike `undefined` vs `null`).
    fn first_drift(path: &str, got: &Value, want: &Value) -> Option<String> {
        match (got, want) {
            (Value::Object(a), Value::Object(b)) => {
                let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
                keys.sort();
                keys.dedup();
                keys.into_iter().find_map(|key| match (a.get(key), b.get(key)) {
                    (Some(a), Some(b)) => first_drift(&format!("{path}.{key}"), a, b),
                    (a, b) => Some(format!("{path}.{key}: desktop {a:?} ≠ web {b:?}")),
                })
            }
            (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
                a.iter().zip(b).enumerate().find_map(|(index, (a, b))| first_drift(&format!("{path}[{index}]"), a, b))
            }
            (a, b) if a == b => None,
            (a, b) => Some(format!("{path}: desktop {a} ≠ web {b}")),
        }
    }

    fn assert_same(name: &Value, got: &Value, want: &Value) {
        if let Some(drift) = first_drift("", &normalized(got), &normalized(want)) {
            panic!("{name}: {drift}");
        }
    }

    /// code-view-replay.ts `codeWorld`: `scenario` (absent), `empty`, `github`.
    fn world(name: &Value) -> Value {
        let mut world = fixture()["world"].clone();
        match name.as_str() {
            Some("empty") => {
                world["refs"] = json!({"defaultBranch": null, "refs": [], "branchCount": 0, "tagCount": 0});
                world["commitCount"] = Value::Null;
                world["folders"] = json!({});
                world["lastCommits"] = json!({});
                world["blobs"] = json!({});
                world["blame"] = json!({});
                world["files"] = json!({"commit": "", "paths": [], "truncated": false});
                world["log"] = json!({"commits": [], "next": null});
            }
            Some("github") => {
                world["repo"] = json!({"fullName": "acme/engine", "cloneUrl": "https://github.com/acme/engine.git"});
                world["commitCount"] = Value::Null;
            }
            _ => {}
        }
        world
    }

    fn at(map: &Value, key: &str) -> Option<Value> {
        map.get(key).filter(|v| !v.is_null()).cloned()
    }

    fn strings(value: &Value) -> Vec<String> {
        value.as_array().map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
    }

    /// code-view-replay.ts `codeCaseInput`.
    fn case_input(case: &Value) -> CodeViewInput {
        let world = world(&case["world"]);
        let route: CodeRoute = serde_json::from_value(case["route"].clone()).unwrap();
        let pending = strings(&case["pending"]);
        let file = matches!(route.kind, CodeRouteKind::Blob | CodeRouteKind::Blame);
        let folder = if route.kind == CodeRouteKind::Tree { at(&world["folders"], &route.path) } else { None };
        let readme = folder.as_ref().and_then(|folder| {
            array(folder, "entries").iter().find(|entry| str_of(entry, "kind") == "file" && str_of(entry, "name").to_lowercase() == "readme.md").cloned()
        });
        let mut input = CodeViewInput {
            repo: serde_json::from_value(world["repo"].clone()).unwrap(),
            phone: case["phone"].as_bool() == Some(true),
            now: str_of(&world, "now").to_string(),
            refs: at(&world, "refs"),
            ref_matches: case["refMatches"].as_array().cloned(),
            last_commits: match route.kind {
                CodeRouteKind::Tree => at(&world["lastCommits"], &route.path),
                _ if file => at(&world["lastCommits"], parent_path(&route.path)),
                _ => None,
            },
            readme: readme.and_then(|entry| at(&world["blobs"], str_of(&entry, "path"))),
            blob: if file { at(&world["blobs"], &route.path) } else { None },
            blame: if route.kind == CodeRouteKind::Blame { at(&world["blame"], &route.path) } else { None },
            files: at(&world, "files"),
            folder,
            expanded: strings(&case["expanded"]),
            query: case["query"].as_str().unwrap_or_default().to_string(),
            commit_count: world["commitCount"].as_i64(),
            route,
            pending: pending.clone(),
        };
        for key in &pending {
            match key.as_str() {
                "refs" => input.refs = None,
                "folder" => input.folder = None,
                "lastCommits" => input.last_commits = None,
                "readme" => input.readme = None,
                "blob" => input.blob = None,
                "blame" => input.blame = None,
                "files" => input.files = None,
                other => panic!("unknown pending {other}"),
            }
        }
        input
    }

    #[test]
    fn code_view_cases_replay() {
        let cases = fixture()["cases"].as_array().unwrap();
        assert!(cases.len() >= 30);
        for case in cases {
            let screen = serde_json::to_value(code_view_screen(&case_input(case))).unwrap();
            assert_same(&case["name"], &screen, &case["screen"]);
        }
    }

    #[test]
    fn code_view_commits_cases_replay() {
        let cases = fixture()["commitsCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let world = world(&case["world"]);
            let pending = strings(&case["pending"]);
            let log = if pending.iter().any(|p| p == "log") {
                None
            } else if case["lastPage"].as_bool() == Some(true) {
                let mut log = world["log"].clone();
                log["next"] = Value::Null;
                Some(log)
            } else {
                Some(world["log"].clone())
            };
            let tree = code_commits_tree(&CodeCommitsInput {
                repo: serde_json::from_value(world["repo"].clone()).unwrap(),
                r#ref: case["ref"].as_str().unwrap().to_string(),
                path: case["path"].as_str().unwrap().to_string(),
                phone: case["phone"].as_bool() == Some(true),
                utc_offset_minutes: case["utcOffsetMinutes"].as_i64().unwrap_or(60),
                refs: at(&world, "refs"),
                ref_matches: case["refMatches"].as_array().cloned(),
                log,
                loading_more: false,
                pending,
            });
            assert_same(&case["name"], &tree, &case["tree"]);
        }
    }

    #[test]
    fn code_view_split_cases() {
        for case in fixture()["splitCases"].as_array().unwrap() {
            let (r, path) = parse_code_splat(case["splat"].as_str().unwrap(), &strings(&case["refs"]));
            assert_eq!(json!({"ref": r, "path": path}), case["expected"], "{}", case["splat"]);
        }
    }

    #[test]
    fn code_view_candidate_cases() {
        for case in fixture()["candidateCases"].as_array().unwrap() {
            assert_eq!(json!(code_splat_candidates(case["splat"].as_str().unwrap())), case["expected"], "{}", case["splat"]);
        }
    }

    #[test]
    fn code_view_href_cases() {
        for case in fixture()["hrefCases"].as_array().unwrap() {
            let got = code_href(case["kind"].as_str().unwrap(), case["ref"].as_str().unwrap(), case["path"].as_str().unwrap(), case["selection"].as_str());
            assert_eq!(got, case["expected"].as_str().unwrap(), "{case}");
        }
    }

    #[test]
    fn code_view_bytes_cases() {
        for case in fixture()["bytesCases"].as_array().unwrap() {
            let bytes = case.as_f64().or_else(|| case["bytes"].as_f64()).unwrap();
            assert_eq!(format_bytes(bytes), case["expected"].as_str().unwrap(), "{bytes}");
        }
    }

    #[test]
    fn code_view_age_cases() {
        for case in fixture()["ageCases"].as_array().unwrap() {
            assert_eq!(short_age(case["at"].as_str().unwrap(), case["now"].as_str().unwrap()), case["expected"].as_str().unwrap(), "{case}");
        }
    }

    #[test]
    fn code_view_loc_cases() {
        for case in fixture()["locCases"].as_array().unwrap() {
            let text = case.as_str().or_else(|| case["text"].as_str()).unwrap();
            assert_eq!(code_loc(text), case["expected"].as_i64().unwrap(), "{text:?}");
        }
    }

    #[test]
    fn code_view_rank_cases() {
        let world = world(&Value::Null);
        for case in fixture()["rankCases"].as_array().unwrap() {
            let paths: Vec<String> = case.get("paths").unwrap_or(&world["files"]["paths"]).as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()).collect();
            let want: Vec<String> = case["expected"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()).collect();
            assert_eq!(rank_goto_paths(&paths, case["query"].as_str().unwrap()), want, "{case}");
        }
    }

    #[test]
    fn code_view_info_cases() {
        let world = world(&Value::Null);
        let got: Vec<Value> = world["blobs"].as_object().unwrap().values().map(|blob| json!({"path": str_of(blob, "path"), "expected": blob_info(blob)})).collect();
        assert_eq!(Value::Array(got), fixture()["infoCases"]);
    }

    #[test]
    fn code_view_tree_item_cases() {
        let world = world(&Value::Null);
        let paths = file_paths(&world["files"]);
        for case in fixture()["treeItemCases"].as_array().unwrap() {
            let route: CodeRoute = serde_json::from_value(case["route"].clone()).unwrap();
            let open = code_tree_open(&route, &strings(&case["expanded"]));
            assert_eq!(json!(open.iter().collect::<Vec<_>>()), case["open"], "{}", case["route"]);
            assert_same(&case["route"], &Value::Array(code_tree_items(&paths, &open)), &case["items"]);
        }
    }

    #[test]
    fn code_view_has_commits() {
        assert_eq!(code_has_commits(None), None);
        assert_eq!(code_has_commits(Some(&json!({"refs": []}))), Some(false));
        assert_eq!(code_has_commits(Some(&fixture()["world"]["refs"])), Some(true));
    }
}
