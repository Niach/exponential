//! #EXP-1616 THE REPO PAGE ×4 (`packages/domain-contract/src/repo-page.ts`'s
//! twin, iOS ExpCore `RepoPage`, Android `domain/RepoPage.kt`): the PR tree,
//! the branch list, a repo row's checks rollup on Settings › Repositories and
//! the tab a route opens. Byte-locked by `fixtures/repo-page.json` (its
//! `$comment` is the spec); pure.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::rows::PullRequestRow;

const REPO_PAGE_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/repo-page.json");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RepoTabSpec {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ProviderCopy {
    pub github: String,
    pub ecode: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCopy {
    pub title: String,
    pub github: String,
    pub ecode: String,
    pub name: String,
    pub default_branch: String,
    pub mirror: String,
    pub mirror_url: String,
    pub cancel: String,
    pub create: String,
}

/// #EXP-2171 NEW › REPOSITORY (`copy.new`): the creation page.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewRepositoryCopy {
    pub title: String,
    pub hosted: String,
    pub hosted_hint: String,
    pub github: String,
    pub github_hint: String,
    pub description: String,
    pub run_ci: String,
    pub create: String,
    pub link: String,
    pub connect_github: String,
    /// #EXP-2176: the hosted form's Sync with GitHub (a mode `Select`).
    pub sync: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EmptyCopy {
    pub empty: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BranchesCopy {
    pub empty: String,
    pub default: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoSettingsCopy {
    pub provider: String,
    pub default_branch: String,
    pub clone_url: String,
    pub backups: String,
    pub no_backups: String,
    pub restore: String,
    pub restore_title: String,
    pub restore_confirm: String,
    /// #EXP-2176 SYNC: the `Section` title and its rows.
    pub sync: String,
    pub sync_mode: String,
    pub sync_url: String,
    pub sync_token: String,
    pub last_synced: String,
    /// #EXP-2171: the managers' last row, opening prompts.json
    /// `remove-repository`.
    pub remove: String,
}

/// #EXP-2176 (`copy.sync`): the mode labels and the sync's outcome words.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncCopy {
    pub none: String,
    pub mirror: String,
    pub import: String,
    pub never: String,
    pub failed: String,
    pub token_saved: String,
}

impl SyncCopy {
    /// A mode's label (`none` | `mirror` | `import`; unknown = Off).
    pub fn mode(&self, mode: &str) -> &str {
        match mode {
            "mirror" => &self.mirror,
            "import" => &self.import,
            _ => &self.none,
        }
    }
}

/// One checks state's chip: its label and dot tone (green | amber | red).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CheckChipCopy {
    pub label: String,
    pub tone: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChecksCopy {
    pub success: CheckChipCopy,
    pub pending: CheckChipCopy,
    pub failure: CheckChipCopy,
}

impl ChecksCopy {
    /// The chip of a rollup / PR checks state (`None` = no chip).
    pub fn of(&self, state: &str) -> Option<&CheckChipCopy> {
        match state {
            "success" => Some(&self.success),
            "pending" => Some(&self.pending),
            "failure" => Some(&self.failure),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RepoPageCopy {
    pub provider: ProviderCopy,
    pub add: AddCopy,
    pub new: NewRepositoryCopy,
    pub pulls: EmptyCopy,
    pub runs: EmptyCopy,
    pub branches: BranchesCopy,
    pub settings: RepoSettingsCopy,
    pub sync: SyncCopy,
    pub checks: ChecksCopy,
}

impl ProviderCopy {
    /// The provider Badge's words (`github` | `ecode`; unknown = GitHub).
    pub fn label(&self, provider: &str) -> &str {
        if provider == "ecode" { &self.ecode } else { &self.github }
    }
}

/// `fixtures/repo-page.json` minus its cases.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RepoPageSpec {
    pub tabs: Vec<RepoTabSpec>,
    pub copy: RepoPageCopy,
}

pub static REPO_PAGE: LazyLock<RepoPageSpec> =
    LazyLock::new(|| serde_json::from_str(REPO_PAGE_JSON).expect("repo-page.json parses"));

/// One PR as the folds read it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoPr {
    pub id: String,
    pub number: i64,
    pub title: Option<String>,
    pub head: String,
    pub base: String,
    pub state: String,
    pub checks_state: String,
}

impl RepoPr {
    /// A synced `pull_requests` row (absent fields = empty / `none`).
    pub fn from_row(row: &PullRequestRow) -> Self {
        Self {
            id: row.id.clone(),
            number: row.number.unwrap_or(0),
            title: row.title.clone(),
            head: row.head.clone().unwrap_or_default(),
            base: row.base.clone().unwrap_or_default(),
            state: row.state.clone().unwrap_or_default(),
            checks_state: row.checks_state.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "none".into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoPrRow {
    pub id: String,
    pub number: i64,
    /// `#<number>`.
    pub identifier: String,
    pub title: String,
    pub depth: usize,
    /// `<head> → <base>`.
    pub subtitle: String,
    pub draft: bool,
    /// The rollup chip; `None` = no checks (no chip).
    pub checks: Option<String>,
}

fn live(pr: &RepoPr) -> bool {
    pr.state == "open" || pr.state == "draft"
}

/// The live PRs as a tree: a PR's parent is the live PR whose head is its
/// base (lowest number when two share a head). Roots newest first; children
/// oldest first, depth-first; a loop starts at its newest member.
pub fn repo_pr_tree(prs: &[RepoPr]) -> Vec<RepoPrRow> {
    let live: Vec<&RepoPr> = prs.iter().filter(|pr| live(pr)).collect();
    let mut ascending = live.clone();
    ascending.sort_by_key(|pr| pr.number);
    let mut by_head: HashMap<&str, &RepoPr> = HashMap::new();
    for pr in &ascending {
        by_head.entry(pr.head.as_str()).or_insert(pr);
    }
    let mut children: HashMap<&str, Vec<&RepoPr>> = HashMap::new();
    let mut roots: Vec<&RepoPr> = Vec::new();
    for pr in &live {
        match by_head.get(pr.base.as_str()).filter(|parent| parent.id != pr.id) {
            Some(parent) => children.entry(parent.id.as_str()).or_default().push(pr),
            None => roots.push(pr),
        }
    }
    for list in children.values_mut() {
        list.sort_by_key(|pr| pr.number);
    }
    let mut rows = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    fn visit<'a>(
        pr: &'a RepoPr,
        depth: usize,
        children: &HashMap<&str, Vec<&'a RepoPr>>,
        seen: &mut HashSet<&'a str>,
        rows: &mut Vec<RepoPrRow>,
    ) {
        if !seen.insert(pr.id.as_str()) {
            return;
        }
        rows.push(RepoPrRow {
            id: pr.id.clone(),
            number: pr.number,
            identifier: format!("#{}", pr.number),
            title: pr.title.clone().unwrap_or_default(),
            depth,
            subtitle: format!("{} → {}", pr.head, pr.base),
            draft: pr.state == "draft",
            checks: (pr.checks_state != "none").then(|| pr.checks_state.clone()),
        });
        if let Some(kids) = children.get(pr.id.as_str()) {
            for child in kids {
                visit(child, depth + 1, children, seen, rows);
            }
        }
    }
    roots.sort_by_key(|pr| std::cmp::Reverse(pr.number));
    for root in roots {
        visit(root, 0, &children, &mut seen, &mut rows);
    }
    let mut descending = live;
    descending.sort_by_key(|pr| std::cmp::Reverse(pr.number));
    for pr in descending {
        visit(pr, 0, &children, &mut seen, &mut rows);
    }
    rows
}

/// #EXP-2742: the Pull requests tab with a PR link's `?pr=` focus: the live
/// tree, plus the focused PR's row last when it is merged or closed; the
/// second value = its row's index (`None` = none).
pub fn repo_pr_focus(prs: &[RepoPr], focus: Option<i64>) -> (Vec<RepoPrRow>, Option<usize>) {
    let mut rows = repo_pr_tree(prs);
    if let Some(target) = focus.and_then(|number| prs.iter().find(|pr| pr.number == number)) {
        if !live(target) {
            rows.push(RepoPrRow {
                id: target.id.clone(),
                number: target.number,
                identifier: format!("#{}", target.number),
                title: target.title.clone().unwrap_or_default(),
                depth: 0,
                subtitle: format!("{} → {}", target.head, target.base),
                draft: false,
                checks: (target.checks_state != "none").then(|| target.checks_state.clone()),
            });
        }
    }
    let index = focus.and_then(|number| rows.iter().position(|row| row.number == number));
    (rows, index)
}

/// A synced repository as the link resolvers read it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullLinkRepo {
    pub slug: String,
    pub full_name: String,
    pub provider: String,
}

/// #EXP-2738: the repository a hosted PR's url (`/t/<team>/repos/<name>/pulls/<n>`,
/// built from the FULL NAME) names: the team's hosted repo whose full name is
/// `<team>/<name>`, else its ONE hosted repo whose full name ends in
/// `/<name>`, else the repo whose slug is `<name>`.
pub fn pull_link_repo<'a, T>(repos: &'a [T], team_slug: &str, name: &str, key: impl Fn(&T) -> (&str, &str, &str) + Copy) -> Option<&'a T> {
    let hosted: Vec<&T> = repos.iter().filter(|&repo| key(repo).2 == "ecode").collect();
    let exact = format!("{team_slug}/{name}");
    if let Some(repo) = hosted.iter().copied().find(|&repo| key(repo).1 == exact) {
        return Some(repo);
    }
    let tail: Vec<&T> = hosted.iter().copied().filter(|&repo| key(repo).1.rsplit('/').next() == Some(name)).collect();
    if tail.len() == 1 {
        return Some(tail[0]);
    }
    repos.iter().find(|&repo| key(repo).0 == name)
}

/// #EXP-2742: the repository a repo, branch or commit link names: the
/// synced repository whose slug is `<name>`, else [`pull_link_repo`].
pub fn repo_link_repo<'a, T>(repos: &'a [T], team_slug: &str, name: &str, key: impl Fn(&T) -> (&str, &str, &str) + Copy) -> Option<&'a T> {
    repos.iter().find(|&repo| key(repo).0 == name).or_else(|| pull_link_repo(repos, team_slug, name, key))
}

/// The key of a [`PullLinkRepo`]: `(slug, full name, provider)`.
pub fn pull_link_key(repo: &PullLinkRepo) -> (&str, &str, &str) {
    (&repo.slug, &repo.full_name, &repo.provider)
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RepoBranch {
    pub name: String,
    pub sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoBranchRow {
    pub name: String,
    /// The first 7 characters of the sha.
    pub sha: String,
    pub is_default: bool,
    /// The live PR whose head this branch is.
    pub pr_number: Option<i64>,
}

/// The default branch first, then by name (code points = `str` order).
pub fn repo_branches(branches: &[RepoBranch], default_branch: &str, prs: &[RepoPr]) -> Vec<RepoBranchRow> {
    // #EXP-2652: each head's lowest live PR, once (not a scan of every PR
    // per branch).
    let mut by_head: HashMap<&str, i64> = HashMap::new();
    for pr in prs.iter().filter(|pr| live(pr)) {
        let number = by_head.entry(pr.head.as_str()).or_insert(pr.number);
        *number = (*number).min(pr.number);
    }
    let mut sorted: Vec<&RepoBranch> = branches.iter().collect();
    sorted.sort_by(|a, b| {
        let (ad, bd) = (a.name == default_branch, b.name == default_branch);
        bd.cmp(&ad).then_with(|| a.name.cmp(&b.name))
    });
    sorted
        .into_iter()
        .map(|branch| RepoBranchRow {
            name: branch.name.clone(),
            sha: branch.sha.chars().take(7).collect(),
            is_default: branch.name == default_branch,
            pr_number: by_head.get(branch.name.as_str()).copied(),
        })
        .collect()
}

/// A repo row's checks chip over its live PRs: failure (any) · pending (any)
/// · success (all with checks) · `None` = none has checks.
pub fn repo_checks_rollup(prs: &[RepoPr]) -> Option<&'static str> {
    let states: Vec<&str> =
        prs.iter().filter(|pr| live(pr) && pr.checks_state != "none").map(|pr| pr.checks_state.as_str()).collect();
    if states.is_empty() {
        None
    } else if states.contains(&"failure") {
        Some("failure")
    } else if states.contains(&"pending") {
        Some("pending")
    } else {
        Some("success")
    }
}

/// The tab a route's `tab` param opens (`repoTab`, #EXP-2227): a known tab,
/// else Code, except Pull requests when the repository has no commit
/// (`has_commits` `None` = not known yet).
pub fn repo_tab(param: Option<&str>, has_commits: Option<bool>) -> &'static str {
    match param {
        Some("code") => "code",
        Some("pulls") => "pulls",
        Some("commits") => "commits",
        Some("runs") => "runs",
        Some("branches") => "branches",
        Some("settings") => "settings",
        _ if has_commits == Some(false) => "pulls",
        _ => "code",
    }
}

/// #EXP-2176: the sync modes the Settings tab offers: Off and Mirror to
/// GitHub always, Import once while the repository has no branch (or
/// already imports).
pub fn repo_sync_modes(mode: &str, empty: bool) -> Vec<&'static str> {
    if empty || mode == "import" { vec!["none", "mirror", "import"] } else { vec!["none", "mirror"] }
}

/// #EXP-2176: a sync URL whose host is not github.com needs the deploy
/// token (GitHub gets the team's App token per job); no URL, no token.
pub fn repo_sync_needs_token(url: Option<&str>) -> bool {
    let text = url.unwrap_or_default().trim();
    if text.is_empty() {
        return false;
    }
    let rest = text.find("://").map_or(text, |at| &text[at + 3..]);
    let host = rest.split('/').next().unwrap_or_default().split(':').next().unwrap_or_default().to_lowercase();
    host != "github.com"
}

/// The merge-train pill label of a live PR row (a draft reads the draft pill).
pub fn merge_pill_label(row: &PullRequestRow) -> String {
    merge_pill(row).label
}

/// The merge-train status pill of a PR row (merge-train.json `statusPill`):
/// its label, glyph and tone, for the repo page's Badge.
pub fn merge_pill(row: &PullRequestRow) -> crate::merge_train::StatusPillView {
    let state = crate::merge_train::pr_merge_state(row);
    crate::merge_train::status_pill(crate::merge_train::StatusPillInput {
        state,
        wait: row.merge_wait.as_deref(),
        position: row.merge_position,
        batch_size: None,
        hold_reason: row.merge_hold.as_deref(),
        stack: false,
        checks: 0,
        held: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(REPO_PAGE_JSON).unwrap()
    }

    fn prs(value: &Value) -> Vec<RepoPr> {
        serde_json::from_value(value.clone()).unwrap()
    }

    #[test]
    fn the_spec_loads() {
        let ids: Vec<&str> = REPO_PAGE.tabs.iter().map(|tab| tab.id.as_str()).collect();
        assert_eq!(ids, ["code", "pulls", "commits", "runs", "branches", "settings"]);
        // repo_tab knows every tab the fixture lists.
        for id in &ids {
            assert_eq!(repo_tab(Some(id), Some(true)), *id);
        }
        assert_eq!(REPO_PAGE.copy.provider.label("ecode"), "Exponential");
        assert_eq!(REPO_PAGE.copy.new.title, "New repository");
        assert_eq!(REPO_PAGE.copy.checks.of("failure").map(|chip| chip.tone.as_str()), Some("red"));
        assert!(REPO_PAGE.copy.checks.of("none").is_none());
    }

    #[test]
    fn repo_page_tree_cases() {
        let fixture = fixture();
        let cases = fixture["treeCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let got = serde_json::to_value(repo_pr_tree(&prs(&case["prs"]))).unwrap();
            assert_eq!(got, case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn repo_page_branch_cases() {
        let fixture = fixture();
        let cases = fixture["branchCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let branches: Vec<RepoBranch> = serde_json::from_value(case["branches"].clone()).unwrap();
            let rows = repo_branches(&branches, case["defaultBranch"].as_str().unwrap(), &prs(&case["prs"]));
            assert_eq!(serde_json::to_value(rows).unwrap(), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn repo_page_rollup_cases() {
        let fixture = fixture();
        let cases = fixture["rollupCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let got = serde_json::to_value(repo_checks_rollup(&prs(&case["prs"]))).unwrap();
            assert_eq!(got, case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn repo_page_tab_cases() {
        let fixture = fixture();
        let cases = fixture["tabCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            assert_eq!(repo_tab(case["param"].as_str(), case["hasCommits"].as_bool()), case["expected"].as_str().unwrap(), "{case}");
        }
    }

    #[test]
    fn repo_page_sync_cases() {
        let fixture = fixture();
        let cases = fixture["syncCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let modes = repo_sync_modes(case["mode"].as_str().unwrap(), case["empty"].as_bool().unwrap());
            let got = serde_json::json!({"modes": modes, "token": repo_sync_needs_token(case["url"].as_str())});
            assert_eq!(got, case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn repo_page_link_cases() {
        let fixture = fixture();
        for key in ["pullLinkCases", "repoLinkCases"] {
            let cases = fixture[key].as_array().unwrap();
            assert!(!cases.is_empty());
            for case in cases {
                let repos: Vec<PullLinkRepo> = serde_json::from_value(case["repos"].clone()).unwrap();
                let (team, name) = (case["teamSlug"].as_str().unwrap(), case["linkName"].as_str().unwrap());
                let got = if key == "pullLinkCases" {
                    pull_link_repo(&repos, team, name, pull_link_key)
                } else {
                    repo_link_repo(&repos, team, name, pull_link_key)
                };
                assert_eq!(got.map(|repo| repo.slug.as_str()), case["expected"].as_str(), "{key}: {}", case["name"]);
            }
        }
    }

    #[test]
    fn repo_page_focus_cases() {
        let fixture = fixture();
        let cases = fixture["focusCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let (rows, focus) = repo_pr_focus(&prs(&case["prs"]), case["focus"].as_i64());
            let got = serde_json::json!({"rows": rows.iter().map(|row| row.identifier.clone()).collect::<Vec<_>>(), "focus": focus});
            assert_eq!(got, case["expected"], "{}", case["name"]);
        }
    }
}
