//! Per-window repository resolver (masterplan v4 §4.2).
//!
//! The five trunk/IDE surfaces — the git bar (§4.3), run bar (§7.5), file tree
//! (§4.5), terminal-dock `+` shell (§4.6) and Source Control screen (§4.4) — all
//! need the same board → repo resolution off the server-only
//! `repositories.list` (never synced). Rather than each firing its own identical
//! network call on every board switch (five concurrent identical queries),
//! this ONE per-window entity runs `repositories.list` once per active
//! team, caches the parsed rows, and exposes the resolution as gpui state
//! the surfaces `cx.observe` + read.
//!
//! The v4 model is one repo per board via `boards.repositoryId`; the server
//! returns each repo with the `boards[]` it backs (the web `repositories.list`
//! loader — `[{ id, name, slug }]`). EXP-1133: the IDE surfaces are
//! REPO-scoped, not board-scoped — [`RepoResolver::lookup_active`] serves the
//! window's picked repo (the shared picker atop Files / Source Control) out
//! of the team's board-backed repos, so the trunk never follows whichever
//! board was last open (the action runner resolves its own `repository_id`
//! off its own `repositories.list` read, off-window).
//!
//! Consumer-driven, like every other load gate in this crate: a surface calls
//! [`RepoResolver::ensure_loaded`] at render time (idempotent — one fetch per
//! team) and reads [`RepoResolver::lookup_active`]. The fetch keys on the active
//! team, so switching boards within a team reuses the cache; the
//! surfaces `cx.observe(&resolver, …)` to re-render when the fetch lands.
//!
//! The cache is NOT restart-scoped (EXP-139): the resolver observes the synced
//! boards collection and refetches when the team's
//! (board → `repository_id`) mapping changes — linking/unlinking a repo on
//! the web (or another client) reaches the trunk surfaces live. The refetch is
//! stale-while-revalidate: the old rows keep serving until the fresh ones land.

use std::collections::HashMap;

use gpui::{
    App, AppContext as _, Context, Entity, Global, SharedString, Subscription, Window, WindowId,
};
use serde::{Deserialize, Serialize};
use sync::Store;

use crate::navigation::{self, Navigation};
use crate::queries;

/// A resolved repository row: the ids the launcher / token paths need plus the
/// board ids it backs (the resolution key).
#[derive(Clone)]
pub struct ResolvedRepo {
    /// `repositories.id` — the input to `repositories.installationToken`.
    pub repository_id: String,
    /// `owner/name` — the clone-root key + the remote's redaction anchor.
    pub full_name: String,
    /// The repo's default branch as the server reported it — `repositories.list`
    /// resolves + heals it against GitHub (L30). `None` only when the API omits
    /// it; NEVER fabricated as `main` here, so a use site that needs a concrete
    /// branch resolves it at use-time from a freshly-minted installation token
    /// (whose `default_branch` is looked up live), not a stale/assumed default.
    pub default_branch: Option<String>,
    /// The board ids this repo backs (`boards.repositoryId` == this repo).
    board_ids: Vec<String>,
}

/// The outcome of a board / trunk lookup against the cached rows.
pub enum RepoLookup {
    /// `repositories.list` has not resolved yet (or the team isn't known).
    Loading,
    /// Resolved: this scope is backed by a repo.
    Found(ResolvedRepo),
    /// Resolved, but no repo backs this scope.
    NotFound,
    /// `repositories.list` failed.
    Error(SharedString),
}

/// The single fetch's lifecycle for the active team.
enum State {
    Idle,
    Loading,
    Ready(Vec<ResolvedRepo>),
    Error(SharedString),
}

/// One per window, shared by all five trunk/IDE surfaces.
pub struct RepoResolver {
    nav: Entity<Navigation>,
    /// The team the cached `state` belongs to; a switch re-fetches.
    team_id: Option<String>,
    state: State,
    /// Stale-fetch guard — bumped per fetch so a superseded team's
    /// in-flight result is dropped.
    generation: u64,
    /// The synced (board → repository) links the current fetch was started
    /// under (EXP-139) — a mismatch means a repo was linked, unlinked, or
    /// retargeted since, so the cached mapping is stale and must refetch.
    fetched_links: Option<Vec<(String, String)>>,
    /// #EXP-2242: the `Ready` rows came off the synced shapes
    /// ([`synced_repos`]), not yet off `repositories.list`.
    seeded: bool,
    _subscriptions: Vec<Subscription>,
}

impl RepoResolver {
    fn new(nav: Entity<Navigation>, cx: &mut Context<Self>) -> Self {
        // EXP-139: `boards.repository_id` is Electric-synced and live, but
        // this cache is built from the server-only `repositories.list` — watch
        // the synced rows so a link change on any client invalidates it.
        let boards = Store::global(cx).collections().boards.clone();
        let subscriptions = vec![cx.observe(&boards, |this: &mut Self, _, cx| {
            this.refresh_if_links_changed(cx);
        })];
        Self {
            nav,
            team_id: None,
            state: State::Idle,
            generation: 0,
            fetched_links: None,
            seeded: false,
            _subscriptions: subscriptions,
        }
    }

    /// Kick the single `repositories.list` fetch for the active team when
    /// first needed or after a team switch. Idempotent — surfaces call it
    /// at render time; only one network call runs per team.
    pub fn ensure_loaded(&mut self, cx: &mut Context<Self>) {
        let team_id = navigation::screen_team_id(&self.nav, cx);
        if team_id.as_deref() != self.team_id.as_deref() {
            self.team_id = team_id;
            self.state = State::Idle;
            self.seeded = false;
        }
        if matches!(self.state, State::Idle) {
            self.start_fetch(cx);
        }
    }

    /// Refetch when the synced (board → repository) links no longer match
    /// what the cached rows were fetched under (EXP-139). An `Idle` cache
    /// refetches on the next `ensure_loaded` anyway, and a `Loading` fetch
    /// re-checks on completion, so only settled states act here.
    fn refresh_if_links_changed(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Ready(_) | State::Error(_)) {
            return;
        }
        let Some(team_id) = self.team_id.clone() else {
            return;
        };
        if self.fetched_links.as_ref() != Some(&links_snapshot(&team_id, cx)) {
            self.start_fetch(cx);
        }
    }

    fn start_fetch(&mut self, cx: &mut Context<Self>) {
        let Some(team_id) = self.team_id.clone() else {
            return; // team not synced yet — a surface re-drives on notify
        };
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };

        // Stale-while-revalidate: a link-change refetch keeps serving the old
        // rows until the fresh ones land. #EXP-2242: a cold or switched cache
        // starts from the synced `repositories` + `boards` rows, so only one
        // whose shapes have not caught up shows the Loading state; the list
        // (the default branch healed against GitHub) replaces them.
        if !matches!(self.state, State::Ready(_)) {
            match synced_repos(&team_id, cx) {
                Some(repos) => {
                    self.state = State::Ready(repos);
                    self.seeded = true;
                }
                None => self.state = State::Loading,
            }
        }
        self.fetched_links = Some(links_snapshot(&team_id, cx));
        self.generation += 1;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    fetch_repos(&trpc, &team_id).map_err(|err| (err.to_string(), matches!(err, api::ApiError::Transport { .. })))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return; // superseded by a team switch
                }
                match result {
                    Ok(repos) => {
                        this.state = State::Ready(repos);
                        this.seeded = false;
                    }
                    Err((err, unreachable)) => {
                        log::warn!("[ui] repo resolver: repositories.list failed: {err}");
                        // A failed REVALIDATION keeps the still-serviceable
                        // rows (the stale-while-revalidate promise) — only a
                        // cold load may surface the error state, else every
                        // trunk surface would regress on a network blip.
                        // #EXP-2242: the synced rows stand in for the list
                        // only while the server is out of reach; an answer
                        // that refuses the list is the error it always was.
                        if !matches!(this.state, State::Ready(_)) || (this.seeded && !unreachable) {
                            this.state = State::Error(err.into());
                            this.seeded = false;
                        }
                    }
                }
                cx.notify();
                // A link that changed while this fetch was in flight still
                // lands: compare once more now that the state settled.
                this.refresh_if_links_changed(cx);
            });
        })
        .detach();
    }

    /// EXP-1133: the repositories the IDE surfaces can show — every repo
    /// backing one of the active team's boards, in sidebar board order
    /// (deduped: two boards on one repo list it once). `None` until
    /// `repositories.list` resolved FOR THE ACTIVE TEAM (a team switch
    /// reads as loading, never as the old team's rows) AND the synced
    /// boards shape reached its first `up-to-date` (EXP-1142): the order
    /// is read off the boards rows, so a `repositories.list` that lands
    /// before the cold-start boards snapshot would otherwise resolve to an
    /// EMPTY scope and flash "No repository linked" on every trunk surface.
    pub fn scope_repos(&self, cx: &App) -> Option<Vec<ResolvedRepo>> {
        let State::Ready(repos) = &self.state else {
            return None;
        };
        let team_id = navigation::screen_team_id(&self.nav, cx)?;
        if self.team_id.as_deref() != Some(team_id.as_str()) {
            return None;
        }
        let collections = Store::global(cx).collections();
        if !collections.boards.read(cx).is_ready() {
            return None; // the boards observer re-renders every surface
        }
        let board_order: Vec<String> = collections
            .boards_in_team(&team_id, cx)
            .iter()
            .map(|board| board.id.clone())
            .collect();
        Some(order_scope_repos(repos, &board_order))
    }

    /// EXP-1133: the ONE repo the window's IDE surfaces (Files, Source
    /// Control, trunk sync, the `+` shell) show: the team's explicit pick
    /// from the shared repo picker while it still backs a board, else the
    /// first of [`Self::scope_repos`]. Deliberately NOT the active board's
    /// repo — browsing boards must never re-scope the trunk underneath.
    pub fn lookup_active(&self, cx: &App) -> RepoLookup {
        if let State::Error(msg) = &self.state {
            return RepoLookup::Error(msg.clone());
        }
        let Some(repos) = self.scope_repos(cx) else {
            return RepoLookup::Loading;
        };
        let picked = navigation::screen_team_id(&self.nav, cx).and_then(|team_id| {
            self.nav.read(cx).picked_repo(&team_id).map(str::to_string)
        });
        match pick_active(&repos, picked.as_deref()) {
            Some(repo) => RepoLookup::Found(repo.clone()),
            None => RepoLookup::NotFound,
        }
    }

    /// Every repo of the active team, board-backed or not (EXP-369: the
    /// settings pane matches LOCAL clones by `owner/name`, and a clone can
    /// outlive the board that pointed at it). `None` until
    /// `repositories.list` resolves.
    pub fn all_repos(&self) -> Option<&[ResolvedRepo]> {
        match &self.state {
            State::Ready(repos) => Some(repos),
            _ => None,
        }
    }
}

/// A team's (board → repository) links from the SYNCED boards rows
/// (EXP-139) — the live signal that a server-only `repositories.list` cache
/// is stale. Shared with the settings Boards/Repositories panes, which
/// cache the same server read. Sorted, so collection iteration order can
/// never look like a link change. Repo-less boards are omitted (unrelated
/// board churn must not force refetches).
pub(crate) fn links_snapshot(team_id: &str, cx: &App) -> Vec<(String, String)> {
    let store = Store::global(cx);
    let boards = store.collections().boards.read(cx);
    let mut links: Vec<(String, String)> = boards
        .iter()
        .filter(|board| board.team_id == team_id)
        .filter_map(|board| {
            board
                .repository_id
                .clone()
                .map(|repository_id| (board.id.clone(), repository_id))
        })
        .collect();
    links.sort();
    links
}

/// #EXP-2242: a team's repositories off the SYNCED rows, as the resolver's
/// rows: what `repositories.list` answers (the team's unarchived
/// repositories with the boards they back) minus its GitHub heal. `None`
/// until both shapes reached their first `up-to-date`.
fn synced_repos(team_id: &str, cx: &App) -> Option<Vec<ResolvedRepo>> {
    let collections = Store::try_global(cx)?.collections();
    let repositories = collections.repositories.read(cx);
    if !repositories.is_ready() || !collections.boards.read(cx).is_ready() {
        return None;
    }
    let rows: Vec<&domain::rows::RepositoryRow> = repositories.iter().filter(|row| row.team_id == team_id).collect();
    Some(resolve_synced(&rows, &links_snapshot(team_id, cx)))
}

/// [`synced_repos`] over the rows and the (board, repository) links, in the
/// list's order (`sort_order`, then the name).
fn resolve_synced(rows: &[&domain::rows::RepositoryRow], links: &[(String, String)]) -> Vec<ResolvedRepo> {
    let mut rows = rows.to_vec();
    rows.sort_by(|a, b| a.sort_order.unwrap_or_default().total_cmp(&b.sort_order.unwrap_or_default()).then_with(|| a.full_name.cmp(&b.full_name)));
    rows.into_iter()
        .map(|row| ResolvedRepo {
            repository_id: row.id.clone(),
            full_name: row.full_name.clone(),
            // The team's pin, else the stored default; never a made-up `main`.
            default_branch: row.default_branch_override.clone().or_else(|| row.default_branch.clone()).filter(|branch| !branch.is_empty()),
            board_ids: links.iter().filter(|(_, repository_id)| *repository_id == row.id).map(|(board_id, _)| board_id.clone()).collect(),
        })
        .collect()
}

/// One `repositories.list` row (the new `boards[]` shape).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoRow {
    id: String,
    full_name: String,
    #[serde(default)]
    default_branch: Option<String>,
    #[serde(default)]
    boards: Vec<BoardRef>,
}

#[derive(Deserialize)]
struct BoardRef {
    id: String,
}

/// `repositories.list` → resolved rows (the new `boards[]` shape). Blocking;
/// the caller runs it off the foreground.
fn fetch_repos(
    trpc: &api::TrpcClient,
    team_id: &str,
) -> Result<Vec<ResolvedRepo>, api::ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        team_id: &'a str,
    }

    let rows: Vec<RepoRow> =
        trpc.query_with_input("repositories.list", &Input { team_id })?;
    Ok(rows.into_iter().map(resolved_from_row).collect())
}

/// EXP-712: the branch a BOARD develops on — its own `default_branch` pin
/// when it has one, else the repo's effective default (which
/// `repositories.list` already resolved team-pin-aware). Mirror of the
/// server's `effectiveBoardBranch`; `None` keeps L30's promise that no
/// caller inherits a fabricated `main`.
pub(crate) fn board_base_branch(
    board_pin: Option<&str>,
    repo_default: Option<&str>,
) -> Option<String> {
    // Each half is emptiness-checked on its own: a blank pin is NOT a pin, so
    // it must fall through to the repo default rather than blanking the row.
    let usable = |branch: Option<&str>| {
        branch
            .map(str::trim)
            .filter(|branch| !branch.is_empty())
            .map(str::to_string)
    };
    usable(board_pin).or_else(|| usable(repo_default))
}

/// EXP-712: one batch, ONE base branch — the run cuts a single
/// `exp/batch-<id8>` branch, so issues whose boards develop on different
/// branches cannot share it. Returns the first disagreeing pair (in
/// selection order) for the blocker message, mirroring the server's own
/// batch refusal. Unknown branches (`None`) never conflict: they degrade to
/// the repo default at mint time, which is the same for one repository.
pub(crate) fn batch_branch_conflict(branches: &[Option<String>]) -> Option<(String, String)> {
    let mut first: Option<&str> = None;
    for branch in branches.iter().filter_map(|branch| branch.as_deref()) {
        match first {
            None => first = Some(branch),
            Some(existing) if existing == branch => {}
            Some(existing) => return Some((existing.to_string(), branch.to_string())),
        }
    }
    None
}

/// EXP-1133: the board-backed repos in `board_order` (sidebar order), each
/// once. Repos whose boards all left the order (trashed/archived) drop out.
fn order_scope_repos(repos: &[ResolvedRepo], board_order: &[String]) -> Vec<ResolvedRepo> {
    let mut ordered: Vec<ResolvedRepo> = Vec::new();
    for board_id in board_order {
        let Some(repo) = repos
            .iter()
            .find(|repo| repo.board_ids.iter().any(|id| id == board_id))
        else {
            continue;
        };
        if !ordered
            .iter()
            .any(|seen| seen.repository_id == repo.repository_id)
        {
            ordered.push(repo.clone());
        }
    }
    ordered
}

/// EXP-1133: the picked repo while it is still in scope, else the first.
fn pick_active<'a>(repos: &'a [ResolvedRepo], picked: Option<&str>) -> Option<&'a ResolvedRepo> {
    picked
        .and_then(|id| repos.iter().find(|repo| repo.repository_id == id))
        .or_else(|| repos.first())
}

/// One `repositories.list` row → [`ResolvedRepo`]. Pure so the branch-handling
/// (L30: keep the server value, never fabricate `main`) is unit-testable.
fn resolved_from_row(row: RepoRow) -> ResolvedRepo {
    ResolvedRepo {
        repository_id: row.id,
        full_name: row.full_name,
        // Keep the server-healed value; an empty/absent field becomes `None` so
        // no consumer inherits a fabricated `main` (they resolve via a token).
        default_branch: row.default_branch.filter(|branch| !branch.is_empty()),
        board_ids: row.boards.into_iter().map(|board| board.id).collect(),
    }
}

// ---------------------------------------------------------------------------
// Per-window registry (mirrors navigation::nav_for_window)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ResolverRegistry {
    by_window: HashMap<WindowId, Entity<RepoResolver>>,
}

impl Global for ResolverRegistry {}

/// The window's repo resolver, created on first access (shared by all five
/// trunk/IDE surfaces in the window). The nav entity it observes is looked up
/// through the same window registry, so every surface + the resolver agree on
/// the active team/board scope.
pub fn repo_resolver_for_window(window: &Window, cx: &mut App) -> Entity<RepoResolver> {
    let window_id = window.window_handle().window_id();
    if let Some(existing) = cx
        .try_global::<ResolverRegistry>()
        .and_then(|registry| registry.by_window.get(&window_id).cloned())
    {
        return existing;
    }
    let nav = navigation::nav_for_window(window, cx);
    let resolver = cx.new(|cx| RepoResolver::new(nav, cx));
    cx.default_global::<ResolverRegistry>()
        .by_window
        .insert(window_id, resolver.clone());
    resolver
}

/// Drop a closed window's entry (called from the `Shell` release hook —
/// entities die with the window; the registry must not leak handles).
pub fn remove_window(window_id: WindowId, cx: &mut App) {
    if let Some(registry) = cx.try_global::<ResolverRegistry>() {
        if registry.by_window.contains_key(&window_id) {
            cx.global_mut::<ResolverRegistry>()
                .by_window
                .remove(&window_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(default_branch: Option<&str>) -> RepoRow {
        RepoRow {
            id: "repo-1".to_string(),
            full_name: "acme/web".to_string(),
            default_branch: default_branch.map(str::to_string),
            boards: vec![BoardRef {
                id: "proj-1".to_string(),
            }],
        }
    }

    #[test]
    fn keeps_the_server_default_branch_verbatim() {
        // A `master`-default repo must round-trip as `master`,
        // never be rewritten to `main`.
        let resolved = resolved_from_row(row(Some("master")));
        assert_eq!(resolved.default_branch.as_deref(), Some("master"));
        assert_eq!(resolved.repository_id, "repo-1");
        assert_eq!(resolved.board_ids, vec!["proj-1".to_string()]);
    }

    /// #EXP-2242: the synced rows resolve like the list's: the team's pin
    /// over the stored default (never a made-up `main`), the boards off the
    /// synced links, the list's order.
    #[test]
    fn synced_rows_resolve_like_the_list() {
        let synced = |value: serde_json::Value| -> domain::rows::RepositoryRow { serde_json::from_value(value).expect("a repositories row") };
        let web = synced(serde_json::json!({"id": "web", "team_id": "t", "full_name": "acme/web", "default_branch": "main", "default_branch_override": "develop", "sort_order": 2}));
        let api = synced(serde_json::json!({"id": "api", "team_id": "t", "full_name": "acme/api", "default_branch": "master", "sort_order": 1}));
        let bare = synced(serde_json::json!({"id": "bare", "team_id": "t", "full_name": "acme/bare", "default_branch": "", "sort_order": 1}));
        let links = vec![("b-web".to_string(), "web".to_string()), ("b-web-2".to_string(), "web".to_string()), ("b-api".to_string(), "api".to_string())];
        let resolved = resolve_synced(&[&web, &api, &bare], &links);
        assert_eq!(ids(&resolved), vec!["api", "bare", "web"]);
        assert_eq!(resolved[0].default_branch.as_deref(), Some("master"));
        assert_eq!(resolved[1].default_branch, None);
        assert!(resolved[1].board_ids.is_empty());
        assert_eq!(resolved[2].default_branch.as_deref(), Some("develop"));
        assert_eq!(resolved[2].board_ids, vec!["b-web".to_string(), "b-web-2".to_string()]);
    }

    fn repo(id: &str, boards: &[&str]) -> ResolvedRepo {
        ResolvedRepo {
            repository_id: id.to_string(),
            full_name: format!("acme/{id}"),
            default_branch: None,
            board_ids: boards.iter().map(|board| board.to_string()).collect(),
        }
    }

    fn ids(repos: &[ResolvedRepo]) -> Vec<&str> {
        repos.iter().map(|repo| repo.repository_id.as_str()).collect()
    }

    /// EXP-1133: the IDE repo list follows sidebar BOARD order, lists a repo
    /// shared by two boards once, and drops repos no listed board backs.
    #[test]
    fn scope_repos_follow_board_order_deduped() {
        let repos = vec![
            repo("api", &["b-api"]),
            repo("web", &["b-web", "b-web-2"]),
            repo("orphan", &["b-trashed"]),
        ];
        let order: Vec<String> = ["b-web", "b-repo-less", "b-api", "b-web-2"]
            .iter()
            .map(|id| id.to_string())
            .collect();
        assert_eq!(ids(&order_scope_repos(&repos, &order)), vec!["web", "api"]);
    }

    /// EXP-1133: an explicit pick wins while it is in scope; a stale or
    /// absent pick falls back to the FIRST repo, never an empty scope.
    #[test]
    fn pick_active_prefers_the_pick_then_the_first() {
        let repos = vec![repo("web", &["b1"]), repo("api", &["b2"])];
        let active = |pick| pick_active(&repos, pick).map(|repo| repo.repository_id.as_str());
        assert_eq!(active(Some("api")), Some("api"));
        assert_eq!(active(Some("gone")), Some("web"));
        assert_eq!(active(None), Some("web"));
        assert!(pick_active(&[], Some("api")).is_none());
    }

    /// EXP-712: the board's own pin wins over the repo default, and an
    /// unpinned board follows the repo — never a fabricated `main`.
    #[test]
    fn board_base_branch_prefers_the_board_pin() {
        assert_eq!(
            board_base_branch(Some("develop"), Some("master")).as_deref(),
            Some("develop")
        );
        assert_eq!(
            board_base_branch(None, Some("master")).as_deref(),
            Some("master")
        );
        assert_eq!(board_base_branch(None, None), None);
        // A blank pin is not a pin (Electric can carry an empty string).
        assert_eq!(
            board_base_branch(Some("  "), Some("master")).as_deref(),
            Some("master")
        );
        assert_eq!(board_base_branch(Some(""), None), None);
    }

    /// EXP-712: a batch is ONE branch. Two boards on one repo developing on
    /// different branches must be refused before the launch, exactly like the
    /// server refuses the remote start.
    #[test]
    fn batch_branch_conflict_names_the_first_disagreeing_pair() {
        let same = vec![
            Some("develop".to_string()),
            Some("develop".to_string()),
            None,
        ];
        assert_eq!(batch_branch_conflict(&same), None);

        let mixed = vec![
            Some("develop".to_string()),
            None,
            Some("master".to_string()),
            Some("release".to_string()),
        ];
        assert_eq!(
            batch_branch_conflict(&mixed),
            Some(("develop".to_string(), "master".to_string()))
        );

        // Nothing known ⇒ nothing to disagree about (all resolve to the
        // repo's own default at mint time).
        assert_eq!(batch_branch_conflict(&[None, None]), None);
    }

    #[test]
    fn absent_or_empty_branch_is_none_never_main() {
        // L30: an absent/empty API value must NOT become a fabricated `main` —
        // it stays `None` so the use site resolves a live value from a token.
        assert_eq!(resolved_from_row(row(None)).default_branch, None);
        assert_eq!(resolved_from_row(row(Some(""))).default_branch, None);
    }
}
