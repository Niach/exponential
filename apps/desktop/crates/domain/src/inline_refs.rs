//! #EXP-2742: THE one tokenizer of inline references
//! (`packages/domain-contract/fixtures/inline-refs.json`, whose `$comment`
//! is the rule): `#IDENT`, `@email`, `~/…` and app URLs, and the chip each
//! one draws. Web `lib/inline-refs.ts`, iOS ExpCore `InlineRefs.swift` and
//! Android `domain/InlineRefs.kt` replay the same cases. Byte offsets: every
//! character the rule names is ASCII, so a token always starts and ends on a
//! character boundary. Display only: nothing here ever serializes.

use crate::app_link::{classify_app_link_in_team, expand_team_link, AppLink};
use crate::ci_run::CiRunStatus;
use crate::repo_page::{pull_link_key, pull_link_repo, repo_link_repo, PullLinkRepo};

/// One reference found in a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineToken {
    Issue { text: String, identifier: String },
    Mention { text: String, email: String },
    /// An in-app link (a route or an `app` path).
    Link { text: String, link: AppLink },
    /// An http(s) link to another origin: a plain link.
    Url { text: String },
}

impl InlineToken {
    pub fn text(&self) -> &str {
        match self {
            Self::Issue { text, .. } | Self::Mention { text, .. } | Self::Link { text, .. } | Self::Url { text } => text,
        }
    }
}

/// A token and where it sits (byte range).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineHit {
    pub start: usize,
    pub end: usize,
    pub token: InlineToken,
}

/// A piece of a text: plain, or a token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineSegment {
    Text(String),
    Token(InlineToken),
}

const STOPS: &[u8] = b" \t\r\n<>()[]`\"'";
const TRAILING: &[u8] = b".,;:!?*_~";

fn is_word(b: Option<u8>) -> bool {
    b.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn link_at(text: &str, at: usize, origin: &str, team: Option<&str>) -> Option<InlineToken> {
    let b = text.as_bytes();
    let head = &b[at..b.len().min(at + 8)];
    let starts = |prefix: &[u8]| head.len() >= prefix.len() && head[..prefix.len()].eq_ignore_ascii_case(prefix);
    let shorthand = starts(b"~/");
    if !shorthand && !starts(b"http://") && !starts(b"https://") {
        return None;
    }
    let prev = at.checked_sub(1).map(|i| b[i]);
    if is_word(prev) || prev == Some(b'[') || prev == Some(b'<') || (prev == Some(b'(') && at >= 2 && b[at - 2] == b']') {
        return None;
    }
    if shorthand && matches!(prev, Some(b'/' | b'.' | b'-' | b'~')) {
        return None;
    }
    let mut end = at;
    while end < b.len() && !STOPS.contains(&b[end]) {
        end += 1;
    }
    while end > at && TRAILING.contains(&b[end - 1]) {
        end -= 1;
    }
    let candidate = &text[at..end];
    match classify_app_link_in_team(candidate, origin, team) {
        AppLink::Ignore => None,
        AppLink::External { .. } => (!shorthand).then(|| InlineToken::Url { text: candidate.to_string() }),
        AppLink::App { .. } if shorthand => None,
        link => Some(InlineToken::Link { text: candidate.to_string(), link }),
    }
}

fn mention_at(text: &str, at: usize) -> Option<InlineToken> {
    let b = text.as_bytes();
    if b[at] != b'@' {
        return None;
    }
    let local = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'%' | b'+' | b'-');
    let domain = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-');
    let mut i = at + 1;
    while i < b.len() && local(b[i]) {
        i += 1;
    }
    if i == at + 1 || b.get(i) != Some(&b'@') {
        return None;
    }
    let domain_start = i + 1;
    let mut run_end = domain_start;
    while run_end < b.len() && domain(b[run_end]) {
        run_end += 1;
    }
    // The longest prefix `X.L` of the run: X non-empty, L two or more letters.
    let mut end = run_end;
    while end > domain_start {
        let mut letters = end;
        while letters > domain_start && b[letters - 1].is_ascii_alphabetic() {
            letters -= 1;
        }
        if end - letters >= 2 && letters - 1 > domain_start && b[letters - 1] == b'.' {
            let token = &text[at..end];
            return Some(InlineToken::Mention { text: token.to_string(), email: token[1..].to_string() });
        }
        end -= 1;
    }
    None
}

fn issue_at(text: &str, at: usize, bare: bool) -> Option<InlineToken> {
    let b = text.as_bytes();
    let prev = at.checked_sub(1).map(|i| b[i]);
    let mut j = at;
    let hashed = b[at] == b'#';
    if hashed {
        if is_word(prev) || prev == Some(b'#') {
            return None;
        }
        j += 1;
        if !b.get(j).is_some_and(u8::is_ascii_alphabetic) {
            return None;
        }
        j += 1;
        while j < b.len() && b[j].is_ascii_alphanumeric() {
            j += 1;
        }
    } else if bare {
        if is_word(prev) || matches!(prev, Some(b'#' | b'-')) || !b[at].is_ascii_uppercase() {
            return None;
        }
        j += 1;
        while j < b.len() && (b[j].is_ascii_uppercase() || b[j].is_ascii_digit()) {
            j += 1;
        }
    } else {
        return None;
    }
    if b.get(j) != Some(&b'-') {
        return None;
    }
    j += 1;
    let digits = j;
    while j < b.len() && b[j].is_ascii_digit() {
        j += 1;
    }
    if j == digits || is_word(b.get(j).copied()) || b.get(j) == Some(&b'-') {
        return None;
    }
    let token = &text[at..j];
    Some(InlineToken::Issue { text: token.to_string(), identifier: token.trim_start_matches('#').to_string() })
}

/// Every token of `text` with its byte range, in order (`cases`). `team` =
/// the surface's team slug (`~/` expands against it); `bare` = bare
/// `EXP-12` identifiers too (agent narration only).
pub fn inline_ref_hits(text: &str, origin: &str, team: Option<&str>, bare: bool) -> Vec<InlineHit> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < b.len() {
        // A non-ASCII byte starts no token (and is a boundary).
        let token = if b[at].is_ascii() {
            link_at(text, at, origin, team).or_else(|| mention_at(text, at)).or_else(|| issue_at(text, at, bare))
        } else {
            None
        };
        match token {
            Some(token) => {
                let end = at + token.text().len();
                out.push(InlineHit { start: at, end, token });
                at = end;
            }
            None => at += 1,
        }
    }
    out
}

/// The text as plain segments and tokens that concatenate back to it.
pub fn inline_refs(text: &str, origin: &str, team: Option<&str>, bare: bool) -> Vec<InlineSegment> {
    let mut out = Vec::new();
    let mut from = 0;
    for hit in inline_ref_hits(text, origin, team, bare) {
        if hit.start > from {
            out.push(InlineSegment::Text(text[from..hit.start].to_string()));
        }
        from = hit.end;
        out.push(InlineSegment::Token(hit.token));
    }
    if from < text.len() {
        out.push(InlineSegment::Text(text[from..].to_string()));
    }
    out
}

/// The tokens alone, in order.
pub fn inline_ref_tokens(text: &str, origin: &str, team: Option<&str>, bare: bool) -> Vec<InlineToken> {
    inline_ref_hits(text, origin, team, bare).into_iter().map(|hit| hit.token).collect()
}

// ── Chips ───────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineChipKind {
    Issue,
    Mention,
    Session,
    Board,
    Agent,
    Repo,
    Pull,
    Branch,
    Commit,
    Ci,
}

impl InlineChipKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::Mention => "mention",
            Self::Session => "session",
            Self::Board => "board",
            Self::Agent => "agent",
            Self::Repo => "repo",
            Self::Pull => "pull",
            Self::Branch => "branch",
            Self::Commit => "commit",
            Self::Ci => "ci",
        }
    }
}

/// `kinds.tones`: the icon's colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineChipTone {
    Green,
    Violet,
    Red,
    Blue,
    Muted,
}

impl InlineChipTone {
    pub fn id(self) -> &'static str {
        match self {
            Self::Green => "green",
            Self::Violet => "violet",
            Self::Red => "red",
            Self::Blue => "blue",
            Self::Muted => "muted",
        }
    }
}

/// THE genUI inline Chip: `icon` = a concept ([`ISSUE_ICON`] = the issue's
/// own status glyph), `ident` painted mono before the label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineChip {
    pub kind: InlineChipKind,
    pub label: String,
    pub icon: Option<&'static str>,
    pub ident: Option<String>,
    pub tone: Option<InlineChipTone>,
}

/// A text run's render: plain text, a plain link or a chip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineShown {
    Text(String),
    Link { text: String, href: String },
    Chip { text: String, href: Option<String>, chip: InlineChip },
}

/// A synced PR as a chip reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlinePull {
    pub title: Option<String>,
    /// open | draft | merged | closed.
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineCiRun {
    pub name: String,
    pub number: i64,
    pub status: CiRunStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineCiJob {
    pub run_id: String,
    pub name: String,
    pub status: CiRunStatus,
}

/// What the viewer has SYNCED, each answer `None` when it does not.
pub trait InlineRefWorld {
    /// By the UPPERCASED identifier: `(identifier, title)`.
    fn issue(&self, _identifier: &str) -> Option<(String, String)> {
        None
    }
    /// By the lowercased email: the member's name.
    fn member(&self, _email: &str) -> Option<String> {
        None
    }
    /// The session's title (`None` inside = untitled).
    fn session(&self, _id: &str) -> Option<Option<String>> {
        None
    }
    /// By slug: the board's name.
    fn board(&self, _slug: &str) -> Option<String> {
        None
    }
    /// #EXP-2767: the team's boards' `(prefix, previous prefixes)`
    /// (renames.json `current_identifier`); empty = no aliases.
    fn board_prefixes(&self) -> Vec<(String, Vec<String>)> {
        Vec::new()
    }
    fn agent(&self, _id: &str) -> Option<String> {
        None
    }
    fn repos(&self) -> Vec<PullLinkRepo> {
        Vec::new()
    }
    fn pull(&self, _repo: &PullLinkRepo, _number: u64) -> Option<InlinePull> {
        None
    }
    fn ci_run(&self, _id: &str) -> Option<InlineCiRun> {
        None
    }
    fn ci_job(&self, _id: &str) -> Option<InlineCiJob> {
        None
    }
}

/// The fixture's `kinds`.
pub const ISSUE_ICON: &str = "status";
pub const SESSION_ICON: &str = "coding-running";
pub const SESSION_BLANK: &str = "Session";
pub const BOARD_ICON: &str = "nav-boards";
pub const AGENT_ICON: &str = "settings-agents";
pub const REPO_ICON: &str = "ui-repository";
pub const BRANCH_ICON: &str = "ui-branch";
pub const COMMIT_ICON: &str = "ui-commit";
pub const SHA_LENGTH: usize = 7;

/// `kinds.pull.states`: the PR pill's icon and colour.
pub fn pull_look(state: &str) -> Option<(&'static str, InlineChipTone)> {
    Some(match state {
        "open" => ("pr-open", InlineChipTone::Green),
        "merged" => ("pr-merged", InlineChipTone::Violet),
        "closed" => ("pr-closed", InlineChipTone::Red),
        "draft" => ("pr-draft", InlineChipTone::Muted),
        _ => return None,
    })
}

/// `kinds.ci.statuses`.
pub fn ci_look(status: CiRunStatus) -> (&'static str, InlineChipTone) {
    match status {
        CiRunStatus::Queued => ("ci-queued", InlineChipTone::Muted),
        CiRunStatus::Running => ("ci-running", InlineChipTone::Blue),
        CiRunStatus::Passed => ("ci-passed", InlineChipTone::Green),
        CiRunStatus::Failed => ("ci-failed", InlineChipTone::Red),
        CiRunStatus::Cancelled => ("ci-skipped", InlineChipTone::Muted),
    }
}

fn issue_chip(world: &dyn InlineRefWorld, identifier: &str) -> Option<InlineChip> {
    let upper = identifier.to_uppercase();
    let (identifier, title) = world.issue(&upper).or_else(|| {
        let prefixes = world.board_prefixes();
        let boards: Vec<(&str, &[String])> = prefixes.iter().map(|(prefix, previous)| (prefix.as_str(), previous.as_slice())).collect();
        let current = crate::renames::current_identifier(&upper, &boards);
        (current != upper).then(|| world.issue(&current)).flatten()
    })?;
    let title = title.trim();
    Some(if title.is_empty() {
        InlineChip { kind: InlineChipKind::Issue, label: identifier, icon: Some(ISSUE_ICON), ident: None, tone: None }
    } else {
        InlineChip { kind: InlineChipKind::Issue, label: title.to_string(), icon: Some(ISSUE_ICON), ident: Some(identifier), tone: None }
    })
}

fn simple(kind: InlineChipKind, icon: &'static str, label: String) -> InlineChip {
    InlineChip { kind, label, icon: Some(icon), ident: None, tone: None }
}

/// The team slug a route link names; `None` = not a route.
pub fn link_team_slug(link: &AppLink) -> Option<&str> {
    match link {
        AppLink::Issue { team_slug, .. }
        | AppLink::IssueRef { team_slug, .. }
        | AppLink::Board { team_slug, .. }
        | AppLink::Session { team_slug, .. }
        | AppLink::Plan { team_slug, .. }
        | AppLink::Chats { team_slug }
        | AppLink::Agent { team_slug, .. }
        | AppLink::AgentHome { team_slug }
        | AppLink::Inbox { team_slug }
        | AppLink::Devices { team_slug }
        | AppLink::Settings { team_slug, .. }
        | AppLink::AppHome { team_slug, .. }
        | AppLink::AppScreen { team_slug, .. }
        | AppLink::Repo { team_slug, .. }
        | AppLink::Pull { team_slug, .. }
        | AppLink::Branch { team_slug, .. }
        | AppLink::Commit { team_slug, .. }
        | AppLink::DesignSystems { team_slug }
        | AppLink::DesignSystem { team_slug, .. }
        | AppLink::CiRun { team_slug, .. } => Some(team_slug),
        AppLink::App { .. } | AppLink::External { .. } | AppLink::Ignore => None,
    }
}

/// The chip a route link draws; `None` = a plain link.
pub fn link_chip(link: &AppLink, team: Option<&str>, world: &dyn InlineRefWorld) -> Option<InlineChip> {
    let team = team.filter(|team| !team.is_empty())?;
    if link_team_slug(link)?.to_lowercase() != team.to_lowercase() {
        return None;
    }
    let repo_of = |name: &str| {
        let repos = world.repos();
        repo_link_repo(&repos, team, name, pull_link_key).cloned()
    };
    match link {
        AppLink::Issue { identifier, .. } | AppLink::IssueRef { identifier, .. } => issue_chip(world, identifier),
        AppLink::Session { session_id, .. } => {
            let title = world.session(session_id)?;
            let title = title.as_deref().map(str::trim).filter(|title| !title.is_empty()).unwrap_or(SESSION_BLANK);
            Some(simple(InlineChipKind::Session, SESSION_ICON, title.to_string()))
        }
        AppLink::Board { board_slug, .. } => world.board(board_slug).map(|name| simple(InlineChipKind::Board, BOARD_ICON, name)),
        AppLink::Agent { agent_id, .. } => world.agent(agent_id).map(|name| simple(InlineChipKind::Agent, AGENT_ICON, name)),
        AppLink::Repo { repo, .. } => repo_of(repo).map(|repo| simple(InlineChipKind::Repo, REPO_ICON, repo.full_name)),
        AppLink::Pull { repo, number, .. } => {
            let repos = world.repos();
            let repo = pull_link_repo(&repos, team, repo, pull_link_key)?;
            let pr = world.pull(repo, *number)?;
            let (icon, tone) = pull_look(&pr.state)?;
            let title = pr.title.as_deref().unwrap_or_default().trim();
            let ident = format!("#{number}");
            Some(if title.is_empty() {
                InlineChip { kind: InlineChipKind::Pull, label: ident, icon: Some(icon), ident: None, tone: Some(tone) }
            } else {
                InlineChip { kind: InlineChipKind::Pull, label: title.to_string(), icon: Some(icon), ident: Some(ident), tone: Some(tone) }
            })
        }
        AppLink::Branch { repo, git_ref, .. } => repo_of(repo).map(|_| simple(InlineChipKind::Branch, BRANCH_ICON, git_ref.clone())),
        AppLink::Commit { repo, sha, .. } => {
            repo_of(repo).map(|_| simple(InlineChipKind::Commit, COMMIT_ICON, sha.chars().take(SHA_LENGTH).collect::<String>().to_lowercase()))
        }
        AppLink::CiRun { run_id, job_id, .. } => {
            let run = world.ci_run(run_id)?;
            let job = job_id.as_deref().and_then(|id| world.ci_job(id)).filter(|job| job.run_id == *run_id);
            let (label, status) = match job {
                Some(job) => (job.name, job.status),
                None => (format!("{} #{}", run.name, run.number), run.status),
            };
            let (icon, tone) = ci_look(status);
            Some(InlineChip { kind: InlineChipKind::Ci, label, icon: Some(icon), ident: None, tone: Some(tone) })
        }
        _ => None,
    }
}

/// One token's render: a chip, a plain link, or `None` = text.
pub fn token_chip(token: &InlineToken, team: Option<&str>, world: &dyn InlineRefWorld) -> Option<InlineShown> {
    match token {
        InlineToken::Issue { text, identifier } => {
            let chip = issue_chip(world, identifier)?;
            let href = format!("~/issues/{}", chip.ident.as_deref().unwrap_or(&chip.label));
            Some(InlineShown::Chip { text: text.clone(), href: Some(href), chip })
        }
        InlineToken::Mention { text, email } => {
            let name = world.member(&email.to_lowercase())?;
            let name = name.trim();
            let label = format!("@{}", if name.is_empty() { email.as_str() } else { name });
            Some(InlineShown::Chip { text: text.clone(), href: None, chip: InlineChip { kind: InlineChipKind::Mention, label, icon: None, ident: None, tone: None } })
        }
        InlineToken::Url { text } => Some(InlineShown::Link { text: text.clone(), href: text.clone() }),
        InlineToken::Link { text, link } => Some(match link_chip(link, team, world) {
            Some(chip) => InlineShown::Chip { text: text.clone(), href: Some(text.clone()), chip },
            None => InlineShown::Link { text: text.clone(), href: text.clone() },
        }),
    }
}

/// The render of a text run (`chipCases`): plain text (merged), plain
/// links and chips.
pub fn inline_ref_segments(text: &str, origin: &str, team: Option<&str>, bare: bool, world: &dyn InlineRefWorld) -> Vec<InlineShown> {
    let mut out: Vec<InlineShown> = Vec::new();
    let push = |out: &mut Vec<InlineShown>, piece: &str| {
        if piece.is_empty() {
            return;
        }
        if let Some(InlineShown::Text(last)) = out.last_mut() {
            last.push_str(piece);
        } else {
            out.push(InlineShown::Text(piece.to_string()));
        }
    };
    for segment in inline_refs(text, origin, team, bare) {
        match segment {
            InlineSegment::Text(piece) => push(&mut out, &piece),
            InlineSegment::Token(token) => match token_chip(&token, team, world) {
                Some(shown) => out.push(shown),
                None => push(&mut out, token.text()),
            },
        }
    }
    out
}

/// #EXP-1674 / #EXP-2742: a `hostLinks` Text's links (an app surface's Row
/// subtitle): every token as a plain link, `#IDENT` through its issue's team
/// (`team_of`, `None` = unresolved = text, #EXP-2664); `None` = no link.
pub fn inline_text_links(
    text: &str,
    origin: &str,
    team: Option<&str>,
    team_of: impl Fn(&str) -> Option<String>,
) -> Option<Vec<(String, Option<String>)>> {
    let mut linked = false;
    let out: Vec<(String, Option<String>)> = inline_refs(text, origin, team, false)
        .into_iter()
        .map(|segment| match segment {
            InlineSegment::Text(piece) => (piece, None),
            InlineSegment::Token(InlineToken::Mention { text, .. }) => (text, None),
            InlineSegment::Token(InlineToken::Issue { text, identifier }) => {
                let href = expand_team_link(&format!("~/issues/{identifier}"), team_of(&identifier).as_deref());
                linked |= href.is_some();
                (text, href)
            }
            InlineSegment::Token(token) => {
                linked = true;
                let text = token.text().to_string();
                (text.clone(), Some(text))
            }
        })
        .collect();
    linked.then_some(out)
}

// ── Bare app URLs in markdown ───────────────────────────────────────────────

fn fence_mark(line: &str) -> Option<&'static str> {
    let rest = line.trim_start_matches(' ');
    if line.len() - rest.len() > 3 {
        return None;
    }
    if rest.starts_with("```") {
        Some("```")
    } else if rest.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
}

/// A bare app URL that chips, as its team shorthand; `None` = as written.
fn shorthand_of(token: &InlineToken, team: &str, world: &dyn InlineRefWorld) -> Option<String> {
    let InlineToken::Link { text, link } = token else { return None };
    let scheme = text.find("://")?;
    link_chip(link, Some(team), world)?;
    let rest = &text[scheme + 3..];
    let path = &rest[rest.find(['/', '?', '#']).unwrap_or(rest.len())..];
    let plain = &path[..path.find('#').unwrap_or(path.len())];
    let after = plain.strip_prefix("/t/")?;
    let end = after.find(['/', '?'])?;
    if end == 0 || after.as_bytes()[end] != b'/' {
        return None;
    }
    Some(format!("~/{}", &after[end + 1..]))
}

fn urls_of_line(line: &str, origin: &str, team: &str, world: &dyn InlineRefWorld, out: &mut String) {
    let b = line.as_bytes();
    let mut at = 0;
    while at < b.len() {
        let ch = b[at];
        if ch == b'`' {
            let run = at + b[at..].iter().take_while(|c| **c == b'`').count();
            let width = run - at;
            let mut close = run;
            let mut end = None;
            while close < b.len() {
                if b[close] != b'`' {
                    close += 1;
                    continue;
                }
                let close_run = close + b[close..].iter().take_while(|c| **c == b'`').count();
                if close_run - close == width {
                    end = Some(close_run);
                    break;
                }
                close = close_run;
            }
            let stop = end.unwrap_or(run);
            out.push_str(&line[at..stop]);
            at = stop;
            continue;
        }
        if ch == b'h' || ch == b'H' {
            if let Some(token) = link_at(line, at, origin, Some(team)) {
                match shorthand_of(&token, team, world) {
                    Some(short) => out.push_str(&short),
                    None => out.push_str(token.text()),
                }
                at += token.text().len();
                continue;
            }
        }
        let next = line[at..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&line[at..at + next]);
        at += next;
    }
}

/// Markdown with every bare app URL that chips rewritten to its `~/` form,
/// outside fences and code spans (`proseCases`). Display only.
pub fn inline_app_urls(markdown: &str, origin: &str, team: Option<&str>, world: &dyn InlineRefWorld) -> String {
    let Some(team) = team.filter(|team| !team.is_empty()) else { return markdown.to_string() };
    if !markdown.contains("://") {
        return markdown.to_string();
    }
    let mut fence: Option<&str> = None;
    let mut out = String::with_capacity(markdown.len());
    for (index, line) in markdown.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        if let Some(mark) = fence_mark(line) {
            match fence {
                None => fence = Some(mark),
                Some(open) if open == mark => fence = None,
                Some(_) => {}
            }
            out.push_str(line);
        } else if fence.is_some() {
            out.push_str(line);
        } else {
            urls_of_line(line, origin, team, world, &mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::collections::HashMap;

    const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/inline-refs.json");

    fn fixture() -> Value {
        serde_json::from_str(FIXTURE).expect("inline-refs.json parses")
    }

    fn status(id: &str) -> CiRunStatus {
        match id {
            "queued" => CiRunStatus::Queued,
            "running" => CiRunStatus::Running,
            "passed" => CiRunStatus::Passed,
            "failed" => CiRunStatus::Failed,
            "cancelled" => CiRunStatus::Cancelled,
            other => panic!("unknown status {other}"),
        }
    }

    struct World(Value);

    impl InlineRefWorld for World {
        fn issue(&self, identifier: &str) -> Option<(String, String)> {
            self.0["issues"][identifier].as_str().map(|title| (identifier.to_string(), title.to_string()))
        }
        fn member(&self, email: &str) -> Option<String> {
            self.0["members"][email].as_str().map(str::to_string)
        }
        fn session(&self, id: &str) -> Option<Option<String>> {
            self.0["sessions"][id].as_str().map(|title| Some(title.to_string()))
        }
        fn board(&self, slug: &str) -> Option<String> {
            self.0["boards"][slug].as_str().map(str::to_string)
        }
        fn board_prefixes(&self) -> Vec<(String, Vec<String>)> {
            self.0["boardPrefixes"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .map(|b| {
                            let previous = b["previousPrefixes"].as_array().map(|p| p.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                            (b["prefix"].as_str().unwrap_or_default().to_string(), previous)
                        })
                        .collect()
                })
                .unwrap_or_default()
        }
        fn agent(&self, id: &str) -> Option<String> {
            self.0["agents"][id].as_str().map(str::to_string)
        }
        fn repos(&self) -> Vec<PullLinkRepo> {
            serde_json::from_value(self.0["repos"].clone()).unwrap()
        }
        fn pull(&self, repo: &PullLinkRepo, number: u64) -> Option<InlinePull> {
            self.0["pulls"].as_array()?.iter().find(|pull| pull["repo"] == json!(repo.slug) && pull["number"] == json!(number)).map(|pull| InlinePull {
                title: pull["title"].as_str().map(str::to_string),
                state: pull["state"].as_str().unwrap().to_string(),
            })
        }
        fn ci_run(&self, id: &str) -> Option<InlineCiRun> {
            let run = self.0["ciRuns"].get(id)?;
            Some(InlineCiRun { name: run["name"].as_str()?.to_string(), number: run["number"].as_i64()?, status: status(run["status"].as_str()?) })
        }
        fn ci_job(&self, id: &str) -> Option<InlineCiJob> {
            let job = self.0["ciJobs"].get(id)?;
            Some(InlineCiJob { run_id: job["runId"].as_str()?.to_string(), name: job["name"].as_str()?.to_string(), status: status(job["status"].as_str()?) })
        }
    }

    /// A case's team: absent = the top level's, `null` = none.
    fn team_of(case: &Value, fixture: &Value) -> Option<String> {
        match case.get("team") {
            Some(team) => team.as_str().map(str::to_string),
            None => fixture["team"].as_str().map(str::to_string),
        }
    }

    fn link_json(link: &AppLink) -> Value {
        match link {
            AppLink::Issue { team_slug, board_slug, identifier } => json!({"kind": "issue", "teamSlug": team_slug, "boardSlug": board_slug, "identifier": identifier}),
            AppLink::IssueRef { team_slug, identifier } => json!({"kind": "issueRef", "teamSlug": team_slug, "identifier": identifier}),
            AppLink::Board { team_slug, board_slug } => json!({"kind": "board", "teamSlug": team_slug, "boardSlug": board_slug}),
            AppLink::Session { team_slug, session_id } => json!({"kind": "session", "teamSlug": team_slug, "sessionId": session_id}),
            AppLink::Plan { team_slug, session_id, message_id } => json!({"kind": "plan", "teamSlug": team_slug, "sessionId": session_id, "messageId": message_id}),
            AppLink::Chats { team_slug } => json!({"kind": "chats", "teamSlug": team_slug}),
            AppLink::Agent { team_slug, agent_id } => json!({"kind": "agent", "teamSlug": team_slug, "agentId": agent_id}),
            AppLink::AgentHome { team_slug } => json!({"kind": "agentHome", "teamSlug": team_slug}),
            AppLink::Inbox { team_slug } => json!({"kind": "inbox", "teamSlug": team_slug}),
            AppLink::Devices { team_slug } => json!({"kind": "devices", "teamSlug": team_slug}),
            AppLink::Settings { team_slug, section } => json!({"kind": "settings", "teamSlug": team_slug, "section": section}),
            AppLink::AppHome { team_slug, app_slug } => json!({"kind": "appHome", "teamSlug": team_slug, "appSlug": app_slug}),
            AppLink::AppScreen { team_slug, app_slug, screen, params } => {
                json!({"kind": "appScreen", "teamSlug": team_slug, "appSlug": app_slug, "screen": screen, "params": params})
            }
            AppLink::Repo { team_slug, repo, tab } => json!({"kind": "repo", "teamSlug": team_slug, "repo": repo, "tab": tab}),
            AppLink::Pull { team_slug, repo, number } => json!({"kind": "pull", "teamSlug": team_slug, "repo": repo, "number": number}),
            AppLink::Branch { team_slug, repo, git_ref } => json!({"kind": "branch", "teamSlug": team_slug, "repo": repo, "ref": git_ref}),
            AppLink::Commit { team_slug, repo, sha } => json!({"kind": "commit", "teamSlug": team_slug, "repo": repo, "sha": sha}),
            AppLink::CiRun { team_slug, run_id, job_id } => json!({"kind": "ciRun", "teamSlug": team_slug, "runId": run_id, "jobId": job_id}),
            AppLink::DesignSystems { team_slug } => json!({"kind": "designSystems", "teamSlug": team_slug}),
            AppLink::DesignSystem { team_slug, design_system_id } => json!({"kind": "designSystem", "teamSlug": team_slug, "designSystemId": design_system_id}),
            AppLink::App { path } => json!({"kind": "app", "path": path}),
            AppLink::External { url } => json!({"kind": "external", "url": url}),
            AppLink::Ignore => json!({"kind": "ignore"}),
        }
    }

    fn token_json(token: &InlineToken) -> Value {
        match token {
            InlineToken::Issue { text, identifier } => json!({"kind": "issue", "text": text, "identifier": identifier}),
            InlineToken::Mention { text, email } => json!({"kind": "mention", "text": text, "email": email}),
            InlineToken::Url { text } => json!({"kind": "url", "text": text}),
            InlineToken::Link { text, link } => json!({"kind": "link", "text": text, "link": link_json(link)}),
        }
    }

    fn shown_json(shown: &InlineShown) -> Value {
        match shown {
            InlineShown::Text(text) => json!(text),
            InlineShown::Link { text, href } => json!({"text": text, "href": href}),
            InlineShown::Chip { text, href, chip } => {
                let mut c = json!({"kind": chip.kind.id(), "label": chip.label});
                if let Some(icon) = chip.icon {
                    c["icon"] = json!(icon);
                }
                if let Some(ident) = &chip.ident {
                    c["ident"] = json!(ident);
                }
                if let Some(tone) = chip.tone {
                    c["tone"] = json!(tone.id());
                }
                let mut out = json!({"text": text, "chip": c});
                if let Some(href) = href {
                    out["href"] = json!(href);
                }
                out
            }
        }
    }

    /// Compare ignoring key order and fields the expected value omits as null.
    fn strip_nulls(value: &Value) -> Value {
        match value {
            Value::Object(map) => Value::Object(map.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), strip_nulls(v))).collect()),
            Value::Array(list) => Value::Array(list.iter().map(strip_nulls).collect()),
            other => other.clone(),
        }
    }

    #[test]
    fn inline_refs_cases() {
        let fixture = fixture();
        let origin = fixture["origin"].as_str().unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        let mut failures = Vec::new();
        for case in cases {
            let text = case["text"].as_str().unwrap();
            let team = team_of(case, &fixture);
            let bare = case["bare"].as_bool().unwrap_or(false);
            let segments = inline_refs(text, origin, team.as_deref(), bare);
            let joined: String = segments
                .iter()
                .map(|segment| match segment {
                    InlineSegment::Text(text) => text.as_str(),
                    InlineSegment::Token(token) => token.text(),
                })
                .collect();
            assert_eq!(joined, text, "{}: segments concatenate back", case["name"]);
            let got = Value::Array(inline_ref_tokens(text, origin, team.as_deref(), bare).iter().map(token_json).collect());
            if strip_nulls(&got) != strip_nulls(&case["tokens"]) {
                failures.push(format!("{}: got {got}, want {}", case["name"], case["tokens"]));
            }
        }
        assert!(failures.is_empty(), "inline-refs cases:\n{}", failures.join("\n"));
    }

    #[test]
    fn inline_refs_chip_cases() {
        let fixture = fixture();
        let origin = fixture["origin"].as_str().unwrap();
        let world = World(fixture["world"].clone());
        let cases = fixture["chipCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        let mut failures = Vec::new();
        for case in cases {
            let team = team_of(case, &fixture);
            let bare = case["bare"].as_bool().unwrap_or(false);
            let got = Value::Array(inline_ref_segments(case["text"].as_str().unwrap(), origin, team.as_deref(), bare, &world).iter().map(shown_json).collect());
            if got != case["segments"] {
                failures.push(format!("{}: got {got}, want {}", case["name"], case["segments"]));
            }
        }
        assert!(failures.is_empty(), "inline-refs chipCases:\n{}", failures.join("\n"));
    }

    #[test]
    fn inline_refs_prose_cases() {
        let fixture = fixture();
        let origin = fixture["origin"].as_str().unwrap();
        let world = World(fixture["world"].clone());
        let cases = fixture["proseCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let team = team_of(case, &fixture);
            let got = inline_app_urls(case["text"].as_str().unwrap(), origin, team.as_deref(), &world);
            assert_eq!(got, case["out"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn inline_refs_kinds_match_the_fixture() {
        let kinds = &fixture()["kinds"];
        assert_eq!(kinds["issue"]["icon"], ISSUE_ICON);
        assert_eq!(kinds["session"]["icon"], SESSION_ICON);
        assert_eq!(kinds["session"]["blank"], SESSION_BLANK);
        assert_eq!(kinds["board"]["icon"], BOARD_ICON);
        assert_eq!(kinds["agent"]["icon"], AGENT_ICON);
        assert_eq!(kinds["repo"]["icon"], REPO_ICON);
        assert_eq!(kinds["branch"]["icon"], BRANCH_ICON);
        assert_eq!(kinds["commit"]["icon"], COMMIT_ICON);
        assert_eq!(kinds["commit"]["shaLength"], SHA_LENGTH);
        let states: HashMap<String, Value> = serde_json::from_value(kinds["pull"]["states"].clone()).unwrap();
        for (state, look) in states {
            let (icon, tone) = pull_look(&state).unwrap();
            assert_eq!(json!({"icon": icon, "tone": tone.id()}), look, "{state}");
        }
        let statuses: HashMap<String, Value> = serde_json::from_value(kinds["ci"]["statuses"].clone()).unwrap();
        for (id, look) in statuses {
            let (icon, tone) = ci_look(status(&id));
            assert_eq!(json!({"icon": icon, "tone": tone.id()}), look, "{id}");
        }
    }
}
