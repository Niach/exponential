//! #EXP-2249 / #EXP-2254: THE ScopePicker's pure model, the desktop mirror of
//! `packages/domain-contract/src/scope-picker.ts`, locked by
//! `fixtures/scope-picker.json` (its `$comment` is the spec; replayed by
//! `tests/scope_picker.rs`). Team mode picks a team (multi = the Assistant's
//! checkboxes), teamBoard a team › board; the default is never silently the
//! first team.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/scope-picker.json");

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeCopy {
    pub suggested: String,
    pub teams: String,
    pub all: String,
    pub more: String,
    pub pair: String,
    pub choose_team: String,
    pub choose_board: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScopeStorage {
    pub key: String,
    pub surfaces: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopePickerSpec {
    pub copy: ScopeCopy,
    pub reason_hints: HashMap<String, Option<String>>,
    pub recent_max: usize,
    pub storage: ScopeStorage,
    pub shortcut: ScopeShortcut,
    pub flash: ScopeFlash,
    pub multi_pick: ScopeMultiPick,
    pub select: ScopeSelectSpec,
}

/// #EXP-2625 `select`: the popup as THE genUI Select.
#[derive(Debug, Clone, Deserialize)]
pub struct ScopeSelectSpec {
    pub copy: ScopeSelectCopy,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeSelectCopy {
    pub only_team: String,
    pub only_this: String,
    pub count: String,
    pub board: String,
    /// #EXP-2628: the phone sheet's titles (the issue move, the create).
    pub move_title: String,
    pub create_title: String,
}

/// #EXP-2321 `multiPick`: the multi arm's copy + test ids.
#[derive(Debug, Clone, Deserialize)]
pub struct ScopeMultiPick {
    pub copy: ScopeMultiCopy,
    #[serde(rename = "testIds")]
    pub test_ids: ScopeMultiTestIds,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScopeMultiCopy {
    pub all: String,
    pub only: String,
    pub done: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScopeMultiTestIds {
    pub all: String,
    pub only: String,
    pub done: String,
}

/// The chord that opens the focused surface's picker (gpui keystroke syntax).
#[derive(Debug, Clone, Deserialize)]
pub struct ScopeShortcut {
    pub desktop: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeFlash {
    pub duration_ms: u64,
}

/// The fixture's constants (copy, reason hints, `recentMax`, storage key).
pub static SCOPE_PICKER: LazyLock<ScopePickerSpec> =
    LazyLock::new(|| serde_json::from_str(FIXTURE).expect("scope-picker.json"));

/// The storage key of a surface's recents (`chat` | `issue` | `share`) for one account.
pub fn scope_recent_key(account: &str, surface: &str) -> String {
    SCOPE_PICKER.storage.key.replace("{account}", account).replace("{surface}", surface)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum ScopeMode {
    #[serde(rename = "team")]
    Team,
    #[serde(rename = "teamBoard")]
    TeamBoard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum ScopeReason {
    #[serde(rename = "context")]
    Context,
    #[serde(rename = "cue:issue")]
    CueIssue,
    #[serde(rename = "cue:repo")]
    CueRepo,
    #[serde(rename = "cue:url")]
    CueUrl,
    #[serde(rename = "recent")]
    Recent,
    #[serde(rename = "activity")]
    Activity,
    #[serde(rename = "only")]
    Only,
    #[serde(rename = "all")]
    All,
}

impl ScopeReason {
    pub fn is_cue(self) -> bool {
        matches!(self, Self::CueIssue | Self::CueRepo | Self::CueUrl)
    }

    pub fn is_lead(self) -> bool {
        matches!(self, Self::Context | Self::CueIssue | Self::CueRepo | Self::CueUrl)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeTeam {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub last_activity_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeBoard {
    pub id: String,
    pub team_id: String,
    pub name: String,
    pub prefix: String,
    pub sort_order: f64,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub repository_id: Option<String>,
    /// #EXP-2628: the board's colour (hex), its glyph's tint in the Select.
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeRepository {
    pub id: String,
    pub team_id: String,
    pub full_name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeIssue {
    pub identifier: String,
    pub board_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeEntry {
    pub team_id: String,
    #[serde(default)]
    pub board_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeValue {
    #[serde(default)]
    pub team_id: Option<String>,
    #[serde(default)]
    pub board_id: Option<String>,
    #[serde(default)]
    pub team_ids: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeDefault {
    pub team_id: Option<String>,
    pub board_id: Option<String>,
    pub team_ids: Option<Vec<String>>,
    pub reason: Option<ScopeReason>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeContext {
    #[serde(default)]
    pub board_id: Option<String>,
    #[serde(default)]
    pub team_id: Option<String>,
    #[serde(default)]
    pub team_ids: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeCues {
    #[serde(default)]
    pub issue_refs: Vec<String>,
    #[serde(default)]
    pub repository_id: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

/// The viewer's world: teams in sidebar order, boards, repositories, synced issues.
#[derive(Debug, Clone, Deserialize)]
pub struct ScopeWorld {
    pub teams: Vec<ScopeTeam>,
    pub boards: Vec<ScopeBoard>,
    #[serde(default)]
    pub repositories: Vec<ScopeRepository>,
    #[serde(default)]
    pub issues: Vec<ScopeIssue>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeResolveInput {
    #[serde(flatten)]
    pub world: ScopeWorld,
    pub mode: ScopeMode,
    #[serde(default)]
    pub surface: Option<String>,
    #[serde(default)]
    pub multi: bool,
    #[serde(default)]
    pub context: ScopeContext,
    #[serde(default)]
    pub cues: ScopeCues,
    #[serde(default)]
    pub recents: Vec<ScopeEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeOptionsInput {
    #[serde(flatten)]
    pub world: ScopeWorld,
    pub mode: ScopeMode,
    #[serde(default)]
    pub multi: bool,
    #[serde(default)]
    pub recents: Vec<ScopeEntry>,
    #[serde(default)]
    pub resolved: Option<ScopeDefault>,
    #[serde(default)]
    pub query: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopePillInput {
    #[serde(flatten)]
    pub world: ScopeWorld,
    pub mode: ScopeMode,
    #[serde(default)]
    pub multi: bool,
    pub value: ScopeValue,
}

/// #EXP-2668: New issue's board chip (scope-picker.json `chip`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeChipInput {
    #[serde(flatten)]
    pub world: ScopeWorld,
    pub value: ScopeValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeOption {
    pub id: String,
    pub team: String,
    pub board: Option<String>,
    pub label: String,
    pub prefix: Option<String>,
    pub icon: Option<String>,
    pub hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeSection {
    pub id: String,
    pub title: String,
    pub options: Vec<ScopeOption>,
}

struct Index<'a> {
    teams: &'a [ScopeTeam],
    team_by_id: HashMap<&'a str, &'a ScopeTeam>,
    boards_by_team: HashMap<&'a str, Vec<&'a ScopeBoard>>,
    board_by_id: HashMap<&'a str, &'a ScopeBoard>,
}

impl<'a> Index<'a> {
    fn new(world: &'a ScopeWorld) -> Self {
        let team_by_id: HashMap<&str, &ScopeTeam> = world.teams.iter().map(|t| (t.id.as_str(), t)).collect();
        let mut boards_by_team: HashMap<&str, Vec<&ScopeBoard>> = HashMap::new();
        let mut board_by_id = HashMap::new();
        for board in &world.boards {
            if !team_by_id.contains_key(board.team_id.as_str()) {
                continue;
            }
            board_by_id.insert(board.id.as_str(), board);
            boards_by_team.entry(board.team_id.as_str()).or_default().push(board);
        }
        for boards in boards_by_team.values_mut() {
            boards.sort_by(|a, b| a.sort_order.total_cmp(&b.sort_order));
        }
        Self { teams: &world.teams, team_by_id, boards_by_team, board_by_id }
    }

    fn boards_of(&self, team_id: &str) -> &[&'a ScopeBoard] {
        self.boards_by_team.get(team_id).map(Vec::as_slice).unwrap_or(&[])
    }

    fn ordered_boards(&self) -> impl Iterator<Item = &'a ScopeBoard> + '_ {
        self.teams.iter().flat_map(|t| self.boards_of(&t.id).iter().copied())
    }
}

fn github_repo(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &trimmed[8..]
    } else if lower.starts_with("http://") {
        &trimmed[7..]
    } else {
        trimmed
    };
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let mut parts = rest.split('/');
    let host = parts.next()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    if host != "github.com" {
        return None;
    }
    let owner = parts.next().filter(|s| !s.is_empty())?;
    let repo = parts.next().filter(|s| !s.is_empty())?;
    let repo = if repo.to_ascii_lowercase().ends_with(".git") { &repo[..repo.len() - 4] } else { repo };
    Some(format!("{owner}/{repo}").to_lowercase())
}

/// The default scope (spec: explicit context → content cues → last used →
/// most active team → the only team → none).
pub fn resolve_scope_default(input: &ScopeResolveInput) -> ScopeDefault {
    let ix = Index::new(&input.world);
    let none = ScopeDefault { team_id: None, board_id: None, team_ids: None, reason: None };

    if input.multi {
        let stored: HashSet<&str> = input.context.team_ids.iter().flatten().map(String::as_str).collect();
        let picked: Vec<String> = ix.teams.iter().filter(|t| stored.contains(t.id.as_str())).map(|t| t.id.clone()).collect();
        if picked.is_empty() || picked.len() == ix.teams.len() {
            return ScopeDefault { reason: Some(ScopeReason::All), ..none };
        }
        return ScopeDefault { team_ids: Some(picked), reason: Some(ScopeReason::Context), ..none };
    }

    let board_mode = input.mode == ScopeMode::TeamBoard;
    let usable = |team_id: &str| ix.team_by_id.contains_key(team_id) && (!board_mode || !ix.boards_of(team_id).is_empty());
    let board_in = |team_id: &str| -> Option<String> {
        if !board_mode {
            return None;
        }
        let recent = input.recents.iter().find_map(|e| {
            let id = e.board_id.as_deref()?;
            (e.team_id == team_id && ix.board_by_id.get(id).is_some_and(|b| b.team_id == team_id)).then(|| id.to_string())
        });
        recent.or_else(|| ix.boards_of(team_id).first().map(|b| b.id.clone()))
    };
    let at_board = |board: &ScopeBoard, reason: ScopeReason| ScopeDefault {
        team_id: Some(board.team_id.clone()),
        board_id: board_mode.then(|| board.id.clone()),
        team_ids: None,
        reason: Some(reason),
    };
    let at_team = |team_id: &str, reason: ScopeReason| ScopeDefault {
        team_id: Some(team_id.to_string()),
        board_id: board_in(team_id),
        team_ids: None,
        reason: Some(reason),
    };
    let via_repo = |repository_id: &str, reason: ScopeReason| -> Option<ScopeDefault> {
        if let Some(board) = ix.ordered_boards().find(|b| b.repository_id.as_deref() == Some(repository_id)) {
            return Some(at_board(board, reason));
        }
        let repo = input.world.repositories.iter().find(|r| r.id == repository_id)?;
        usable(&repo.team_id).then(|| at_team(&repo.team_id, reason))
    };

    // 1 context
    if let Some(board) = input.context.board_id.as_deref().and_then(|id| ix.board_by_id.get(id)) {
        return at_board(board, ScopeReason::Context);
    }
    if let Some(team_id) = input.context.team_id.as_deref().filter(|id| usable(id)) {
        return at_team(team_id, ScopeReason::Context);
    }

    // 2 cue:issue
    for reference in &input.cues.issue_refs {
        let wanted = reference.trim().to_uppercase();
        let synced = input.world.issues.iter().find(|i| i.identifier.to_uppercase() == wanted);
        if let Some(board) = synced.and_then(|i| ix.board_by_id.get(i.board_id.as_str())) {
            return at_board(board, ScopeReason::CueIssue);
        }
        let Some(dash) = wanted.rfind('-').filter(|d| *d > 0) else { continue };
        let prefix = &wanted[..dash];
        let matches: Vec<&ScopeBoard> = ix.ordered_boards().filter(|b| b.prefix.to_uppercase() == prefix).collect();
        if matches.len() == 1 {
            return at_board(matches[0], ScopeReason::CueIssue);
        }
    }

    // 3 cue:repo
    if let Some(hit) = input.cues.repository_id.as_deref().and_then(|id| via_repo(id, ScopeReason::CueRepo)) {
        return hit;
    }

    // 4 cue:url
    if let Some(linked) = input.cues.url.as_deref().and_then(github_repo) {
        let repo = input.world.repositories.iter().find(|r| r.full_name.to_lowercase() == linked);
        if let Some(hit) = repo.and_then(|r| via_repo(&r.id, ScopeReason::CueUrl)) {
            return hit;
        }
    }

    // 5 recent
    for entry in &input.recents {
        if !usable(&entry.team_id) {
            continue;
        }
        if let Some(board) = entry.board_id.as_deref().and_then(|id| ix.board_by_id.get(id)).filter(|b| b.team_id == entry.team_id) {
            return at_board(board, ScopeReason::Recent);
        }
        return at_team(&entry.team_id, ScopeReason::Recent);
    }

    // 6 activity
    let mut active: Option<&ScopeTeam> = None;
    for team in ix.teams {
        let Some(at) = team.last_activity_at.as_deref() else { continue };
        if !usable(&team.id) {
            continue;
        }
        if active.map_or(true, |a| at > a.last_activity_at.as_deref().unwrap_or("")) {
            active = Some(team);
        }
    }
    if let Some(team) = active {
        return at_team(&team.id, ScopeReason::Activity);
    }

    // 7 only
    let candidates: Vec<&ScopeTeam> = ix.teams.iter().filter(|t| usable(&t.id)).collect();
    if candidates.len() == 1 {
        return at_team(&candidates[0].id, ScopeReason::Only);
    }
    none
}

fn team_option(team: &ScopeTeam) -> ScopeOption {
    ScopeOption { id: team.id.clone(), team: team.id.clone(), board: None, label: team.name.clone(), prefix: None, icon: None, hint: None }
}

fn board_option(board: &ScopeBoard, hint: Option<String>) -> ScopeOption {
    ScopeOption {
        id: board.id.clone(),
        team: board.team_id.clone(),
        board: Some(board.id.clone()),
        label: board.name.clone(),
        prefix: Some(board.prefix.clone()),
        icon: board.icon.clone(),
        hint,
    }
}

/// The popup's sections: Suggested (no query, not multi), then a section per
/// team (teamBoard) or one Teams section (team mode), filtered by `query`.
pub fn scope_options(input: &ScopeOptionsInput) -> Vec<ScopeSection> {
    let ix = Index::new(&input.world);
    let spec = &*SCOPE_PICKER;
    let board_mode = input.mode == ScopeMode::TeamBoard;
    let query = input.query.trim().to_lowercase();
    let mut sections = Vec::new();

    if query.is_empty() && !input.multi {
        let mut entries: Vec<ScopeEntry> = Vec::new();
        if let Some(lead) = &input.resolved {
            if let (Some(team_id), Some(reason)) = (&lead.team_id, lead.reason) {
                if reason.is_lead() {
                    entries.push(ScopeEntry { team_id: team_id.clone(), board_id: lead.board_id.clone() });
                }
            }
        }
        entries.extend(input.recents.iter().cloned());
        let mut seen = HashSet::new();
        let mut options = Vec::new();
        for entry in &entries {
            if options.len() >= spec.recent_max {
                break;
            }
            let Some(team) = ix.team_by_id.get(entry.team_id.as_str()) else { continue };
            let option = if board_mode {
                let Some(board) = entry.board_id.as_deref().and_then(|id| ix.board_by_id.get(id)).filter(|b| b.team_id == team.id) else {
                    continue;
                };
                board_option(board, Some(team.name.clone()))
            } else {
                team_option(team)
            };
            if seen.insert(option.id.clone()) {
                options.push(option);
            }
        }
        if !options.is_empty() {
            sections.push(ScopeSection { id: "suggested".into(), title: spec.copy.suggested.clone(), options });
        }
    }

    let hit = |text: &str| query.is_empty() || text.to_lowercase().contains(&query);
    if board_mode {
        for team in ix.teams {
            let team_hit = hit(&team.name);
            let options: Vec<ScopeOption> = ix
                .boards_of(&team.id)
                .iter()
                .filter(|b| team_hit || hit(&b.name) || hit(&b.prefix))
                .map(|b| board_option(b, None))
                .collect();
            if !options.is_empty() {
                sections.push(ScopeSection { id: team.id.clone(), title: team.name.clone(), options });
            }
        }
    } else {
        let options: Vec<ScopeOption> = ix.teams.iter().filter(|t| hit(&t.name)).map(team_option).collect();
        if !options.is_empty() {
            sections.push(ScopeSection { id: "teams".into(), title: spec.copy.teams.clone(), options });
        }
    }
    sections
}

/// What the pill reads.
pub fn scope_pill_label(input: &ScopePillInput) -> String {
    let ix = Index::new(&input.world);
    let copy = &SCOPE_PICKER.copy;
    if input.multi {
        let picked: HashSet<&str> = input.value.team_ids.iter().flatten().map(String::as_str).collect();
        let teams: Vec<&ScopeTeam> = ix.teams.iter().filter(|t| picked.contains(t.id.as_str())).collect();
        return match teams.len() {
            0 => copy.all.clone(),
            n if n == ix.teams.len() => copy.all.clone(),
            1 => teams[0].name.clone(),
            n => copy.more.replace("{name}", &teams[0].name).replace("{n}", &(n - 1).to_string()),
        };
    }
    if input.mode == ScopeMode::TeamBoard {
        let Some(board) = input.value.board_id.as_deref().and_then(|id| ix.board_by_id.get(id)) else {
            return copy.choose_board.clone();
        };
        let team = ix.team_by_id[board.team_id.as_str()];
        return copy.pair.replace("{team}", &team.name).replace("{board}", &board.name);
    }
    match input.value.team_id.as_deref().and_then(|id| ix.team_by_id.get(id)) {
        Some(team) => team.name.clone(),
        None => copy.choose_team.clone(),
    }
}

/// #EXP-2668: what New issue's board chip reads: `Team › Board`, the board
/// alone while exactly one team has visible boards, `chooseBoard` when nothing
/// (or a board the viewer no longer sees) is picked.
pub fn scope_chip_label(input: &ScopeChipInput) -> String {
    let ix = Index::new(&input.world);
    let copy = &SCOPE_PICKER.copy;
    let Some(board) = input.value.board_id.as_deref().and_then(|id| ix.board_by_id.get(id)) else {
        return copy.choose_board.clone();
    };
    if ix.boards_by_team.len() <= 1 {
        return board.name.clone();
    }
    let team = ix.team_by_id[board.team_id.as_str()];
    copy.pair.replace("{team}", &team.name).replace("{board}", &board.name)
}

/// A successful create's destination leads the surface's recents.
pub fn record_scope_use(recents: &[ScopeEntry], entry: &ScopeEntry) -> Vec<ScopeEntry> {
    let mut out = vec![entry.clone()];
    out.extend(recents.iter().filter(|e| *e != entry).cloned());
    out.truncate(SCOPE_PICKER.recent_max);
    out
}

// ── Live cues (#EXP-2273) ───────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeTextCues {
    pub issue_refs: Vec<String>,
    pub url: Option<String>,
}

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The identifier at the start of `text` (`EXP-12`, no word glued behind).
fn identifier(text: &[u8]) -> Option<usize> {
    if !text.first()?.is_ascii_alphabetic() {
        return None;
    }
    let dash = text.iter().position(|c| !c.is_ascii_alphanumeric()).filter(|at| text[*at] == b'-')?;
    let digits = text[dash + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
    let end = dash + 1 + digits;
    (digits > 0 && !text.get(end).is_some_and(|c| word(*c) || *c == b'-')).then_some(end)
}

/// What a text says about where it goes.
pub fn scope_text_cues(text: &str) -> ScopeTextCues {
    const LINK: &[u8] = b"/issues/";
    let bytes = text.as_bytes();
    let mut issue_refs: Vec<String> = Vec::new();
    for at in 0..bytes.len() {
        let start = if bytes[at] == b'#' && (at == 0 || !(word(bytes[at - 1]) || bytes[at - 1] == b'#')) {
            at + 1
        } else if bytes[at..].starts_with(LINK) {
            at + LINK.len()
        } else {
            continue;
        };
        // An identifier is ASCII: the slice ends on a character.
        let Some(len) = identifier(&bytes[start..]) else { continue };
        let reference = &text[start..start + len];
        if !issue_refs.iter().any(|seen| seen.eq_ignore_ascii_case(reference)) {
            issue_refs.push(reference.to_string());
        }
    }
    ScopeTextCues { issue_refs, url: github_link(text) }
}

/// The first http(s) github.com link of a text.
fn github_link(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let start = (0..lower.len()).filter(|at| lower.is_char_boundary(*at)).find(|at| {
        let rest = &lower[*at..];
        let Some(rest) = rest.strip_prefix("https://").or_else(|| rest.strip_prefix("http://")) else { return false };
        rest.strip_prefix("www.").unwrap_or(rest).starts_with("github.com/")
    })?;
    let link = &text[start..];
    let end = link.find(|c: char| c.is_whitespace() || "<>()[]\"'`".contains(c)).unwrap_or(link.len());
    Some(link[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']).to_string())
}

/// A new chat's `cues.repository_id`: the repository picked by hand, else the
/// one repository every worktree of the device picked by hand belongs to.
pub fn scope_repository_cue(picked: Option<&str>, device_repositories: &[String], repositories: &[ScopeRepository]) -> Option<String> {
    if let Some(picked) = picked.filter(|id| !id.is_empty()) {
        return Some(picked.to_string());
    }
    let name = device_repositories.first()?.to_lowercase();
    if device_repositories.iter().any(|other| other.to_lowercase() != name) {
        return None;
    }
    repositories.iter().find(|repo| repo.full_name.to_lowercase() == name).map(|repo| repo.id.clone())
}

/// What the pill shows after a fresh resolve, and whether it flashes.
/// `picked` = a hand pick, a picked subject or a send in flight.
pub fn scope_follow(opened: &ScopeDefault, held: &ScopeDefault, fresh: &ScopeDefault, picked: bool) -> (ScopeDefault, bool) {
    if picked {
        return (held.clone(), false);
    }
    if fresh.reason.is_some_and(ScopeReason::is_cue) {
        return (fresh.clone(), fresh.team_id != held.team_id || fresh.board_id != held.board_id);
    }
    (if opened.team_id.is_none() { held } else { opened }.clone(), false)
}

// ── The multi arm (#EXP-2321, `multiPick`) ──────────────────────────────────

/// The checked teams, sidebar order; None (or none left) = every team.
fn checked_teams<'a>(teams: &'a [ScopeTeam], team_ids: Option<&[String]>) -> Vec<&'a ScopeTeam> {
    let kept: Vec<&ScopeTeam> = teams.iter().filter(|t| team_ids.is_some_and(|ids| ids.contains(&t.id))).collect();
    if team_ids.is_none() || kept.is_empty() {
        teams.iter().collect()
    } else {
        kept
    }
}

/// A row press: the new checked set (None = every team). `locked` = a team
/// that never unchecks (a plain chat's own).
pub fn scope_multi_toggle(teams: &[ScopeTeam], team_ids: Option<&[String]>, toggle: &str, locked: Option<&str>) -> Option<Vec<String>> {
    let mut checked: HashSet<&str> = checked_teams(teams, team_ids).iter().map(|t| t.id.as_str()).collect();
    if checked.contains(toggle) {
        if checked.len() > 1 && locked != Some(toggle) {
            checked.remove(toggle);
        }
    } else if let Some(team) = teams.iter().find(|t| t.id == toggle) {
        checked.insert(team.id.as_str());
    }
    let next: Vec<String> = teams.iter().filter(|t| checked.contains(t.id.as_str())).map(|t| t.id.clone()).collect();
    (next.len() != teams.len()).then_some(next)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScopeMultiShortcutId {
    All,
    Only,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeMultiShortcut {
    pub id: ScopeMultiShortcutId,
    pub label: String,
    pub enabled: bool,
    pub active: bool,
    /// What a press sets (None = every team; a disabled one sets nothing).
    pub team_ids: Option<Vec<String>>,
}

/// The two chips over the rows: All teams, Only this team. `current` = the
/// surface's team (a plain chat's own, the Assistant's = the selected team).
pub fn scope_multi_shortcuts(teams: &[ScopeTeam], team_ids: Option<&[String]>, current: Option<&str>) -> Vec<ScopeMultiShortcut> {
    let copy = &SCOPE_PICKER.multi_pick.copy;
    let checked = checked_teams(teams, team_ids);
    let every = checked.len() == teams.len();
    let current = teams.iter().find(|t| Some(t.id.as_str()) == current);
    vec![
        ScopeMultiShortcut { id: ScopeMultiShortcutId::All, label: copy.all.clone(), enabled: true, active: every, team_ids: None },
        ScopeMultiShortcut {
            id: ScopeMultiShortcutId::Only,
            label: copy.only.clone(),
            enabled: current.is_some(),
            active: current.is_some_and(|c| !every && checked.len() == 1 && checked[0].id == c.id),
            team_ids: current.map(|c| vec![c.id.clone()]),
        },
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScopeMultiKeyAction {
    Toggle,
    ToggleClear,
    Close,
}

/// A key in the open multi picker's search field (`" "`, `"Enter"`, `"Escape"`, ...).
pub fn scope_multi_key(key: &str, query: &str) -> Option<ScopeMultiKeyAction> {
    let typed = !query.is_empty();
    match key {
        " " => (!typed).then_some(ScopeMultiKeyAction::Toggle),
        "Enter" => Some(if typed { ScopeMultiKeyAction::ToggleClear } else { ScopeMultiKeyAction::Close }),
        "Escape" => Some(ScopeMultiKeyAction::Close),
        _ => None,
    }
}

/// The checked teams' names, sidebar order (the pill's tooltip).
pub fn scope_multi_names(teams: &[ScopeTeam], team_ids: Option<&[String]>) -> Vec<String> {
    checked_teams(teams, team_ids).iter().map(|t| t.name.clone()).collect()
}

/// #EXP-2625 (`select`): the genUI Select node's props every surface mounts
/// for the scope pick (team, multi, team › board).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeSelectInput {
    #[serde(flatten)]
    pub world: ScopeWorld,
    pub mode: ScopeMode,
    #[serde(default)]
    pub multi: bool,
    pub value: ScopeValue,
    #[serde(default)]
    pub current: Option<String>,
    #[serde(default)]
    pub images: HashMap<String, Option<String>>,
    /// The resolved default's reason: its hint is the picked option's description.
    #[serde(default)]
    pub reason: Option<ScopeReason>,
    /// #EXP-2628: the phone sheet's title (`select.copy.move_title` / `create_title`).
    #[serde(default)]
    pub title: Option<String>,
}

/// The picked option carries the default's reason hint as its description.
fn described(mut options: Vec<serde_json::Value>, picked: Option<&str>, reason: Option<ScopeReason>) -> Vec<serde_json::Value> {
    let key = reason.and_then(|r| serde_json::to_value(r).ok()).and_then(|v| v.as_str().map(str::to_string));
    let hint = key.and_then(|k| SCOPE_PICKER.reason_hints.get(&k).cloned().flatten());
    if let (Some(hint), Some(picked)) = (hint, picked) {
        for o in &mut options {
            if o["value"] == serde_json::json!(picked) {
                o["description"] = serde_json::json!(hint);
            }
        }
    }
    options
}

pub fn scope_select_props(input: &ScopeSelectInput) -> serde_json::Value {
    let mut props = scope_select_body(input);
    if let Some(title) = input.title.as_deref().filter(|t| !t.is_empty()) {
        props["title"] = serde_json::json!(title);
    }
    props
}

fn scope_select_body(input: &ScopeSelectInput) -> serde_json::Value {
    use serde_json::json;
    let ix = Index::new(&input.world);
    let copy = &SCOPE_PICKER.copy;
    let sel = &SCOPE_PICKER.select.copy;
    if input.mode == ScopeMode::TeamBoard {
        let mut options = Vec::new();
        for team in ix.teams {
            for board in ix.boards_of(&team.id) {
                let mut o = json!({"label": board.name, "selectedLabel": copy.pair.replace("{team}", &team.name).replace("{board}", &board.name), "value": board.id});
                // #EXP-2628: THE board fallback glyph, tinted in its colour.
                let fallback = if board.repository_id.is_some() { "code" } else { "square-kanban" };
                o["icon"] = json!(board.icon.as_deref().filter(|i| !i.is_empty()).unwrap_or(fallback));
                if let Some(color) = board.color.as_deref().filter(|c| !c.is_empty()) {
                    o["iconColor"] = json!(color);
                }
                o["hint"] = json!(board.prefix);
                o["section"] = json!(team.name);
                options.push(o);
            }
        }
        let options = described(options, input.value.board_id.as_deref(), input.reason);
        return json!({"triggerVariant": "button", "name": "scope", "label": sel.board, "placeholder": copy.choose_board, "value": input.value.board_id.clone().unwrap_or_default(), "options": options});
    }
    let options: Vec<serde_json::Value> = ix
        .teams
        .iter()
        .map(|t| json!({"label": t.name, "value": t.id, "image": input.images.get(&t.id).cloned().flatten().unwrap_or_default(), "section": copy.teams}))
        .collect();
    if !input.multi {
        let options = described(options, input.value.team_id.as_deref(), input.reason);
        return json!({"triggerVariant": "button", "name": "scope", "label": copy.teams, "placeholder": copy.choose_team, "value": input.value.team_id.clone().unwrap_or_default(), "options": options});
    }
    let checked: Vec<&str> = checked_teams(ix.teams, input.value.team_ids.as_deref()).iter().map(|t| t.id.as_str()).collect();
    let current = input.current.as_deref().and_then(|c| ix.team_by_id.get(c));
    let only = match current {
        Some(team) => json!({"label": sel.only_team.replace("{team}", &team.name), "values": [team.id]}),
        None => json!({"label": sel.only_this, "values": [], "disabled": true}),
    };
    json!({"triggerVariant": "button", "name": "scope", "label": copy.teams, "placeholder": copy.choose_team, "multiple": true, "value": checked.join(","),
        "presets": [{"label": copy.all}, only], "countLabel": sel.count, "options": options})
}

/// #EXP-2625: the Select's `change {value}` as the scope value.
pub fn scope_select_change(world: &ScopeWorld, mode: ScopeMode, multi: bool, value: &str, locked: Option<&str>) -> ScopeValue {
    let ix = Index::new(world);
    if mode == ScopeMode::TeamBoard {
        let board = ix.board_by_id.get(value);
        return ScopeValue { team_id: board.map(|b| b.team_id.clone()), board_id: board.map(|b| b.id.clone()), team_ids: None };
    }
    if !multi {
        return ScopeValue { team_id: (!value.is_empty()).then(|| value.to_string()), board_id: None, team_ids: None };
    }
    let mut picked: std::collections::HashSet<&str> = value.split(',').filter(|v| !v.is_empty()).collect();
    if let Some(l) = locked {
        picked.insert(l);
    }
    let ids: Vec<String> = ix.teams.iter().filter(|t| picked.contains(t.id.as_str())).map(|t| t.id.clone()).collect();
    ScopeValue { team_id: None, board_id: None, team_ids: (!ids.is_empty() && ids.len() < ix.teams.len()).then_some(ids) }
}
