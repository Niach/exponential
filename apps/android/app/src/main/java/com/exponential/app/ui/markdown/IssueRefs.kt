package com.exponential.app.ui.markdown

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.compositionLocalOf
import com.exponential.app.data.api.IssuesApi
import com.exponential.app.data.api.SearchIssueHit
import com.exponential.app.data.chatTeamIssues
import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.ExponentialDatabase
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.IssueStatusEntity
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.data.crossTeamOrder
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.IssueIndex
import com.exponential.app.domain.IssueRefMenu
import com.exponential.app.domain.IssueSearch
import com.exponential.app.domain.IssueStatusResolver
import com.exponential.app.domain.ResolvedIssueStatus
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.channelFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf

// Inline `#IDENTIFIER` issue references (masterplan §5e) — the Android
// counterpart of apps/web/src/lib/issue-refs.ts (+ the TipTap decoration in
// issue-ref-extension.ts and the team IssueRefProvider). The token is the
// single GFM interchange form (`#MET-115` stays plain text in the stored
// markdown, like `@email` mentions), so detection happens only at render time:
// MarkdownView pills a token when it resolves to a synced issue in the same
// team and leaves unknown identifiers as plain text, and the editor's
// #-autocomplete (BlockTextField) inserts the plain token. The
// parser/serializer never see these — GFM byte-parity is untouched.

/** An identifier resolved to a visible (Room-synced) issue. */
@Immutable
data class IssueRefTarget(
    val issueId: String,
    override val identifier: String,
    override val title: String = "",
    /**
     * The issue's resolved status (EXP-314) — the chip paints its pie-clock
     * glyph over the token's `#` (EXP-423). Null (a screen that only powers the
     * #-autocomplete, or a not-yet-synced status) renders the chip without a
     * glyph and keeps the `#` visible.
     */
    val resolvedStatus: ResolvedIssueStatus? = null,
    /**
     * EXP-892: the ranking fields of the shared [IssueSearch] engine. Filled
     * wherever a handler is built from Room issues (issue detail, the create
     * screen, the agent + steer composers); a target synthesized from a
     * server hit carries what the hit knew and ranks as the oldest row.
     */
    override val description: String? = null,
    override val createdAt: String? = null,
    override val updatedAt: String? = null,
    /**
     * EXP-922: the builtin status ANCHOR, so the `#` menu lists undone work
     * above finished work like every other search. Null = ranks as open.
     */
    override val status: String? = null,
    /**
     * #EXP-2278: the issue's team — the `#` menu badges another team's row
     * with its name ([IssueRefMenu]). Null = unknown (the menu drops it).
     */
    override val teamId: String? = null,
) : IssueSearch.Row, IssueRefMenu.Row {
    /** [IssueSearch.Row]'s id — this type has called it [issueId] since §5e. */
    override val id: String get() = issueId
}

/**
 * Team-scoped resolver + tap navigation + autocomplete search for
 * `#IDENTIFIER` tokens. Mirrors the web IssueRefProvider: [candidates] is the
 * team's visible issues newest-first, so an empty-query search surfaces
 * fresh work.
 */
@Immutable
class IssueRefHandler(
    /** Visible issues in the team, newest-first (from the Room issues table). */
    val candidates: List<IssueRefTarget>,
    /**
     * Whether [onOpen] actually navigates. False on screens that provide this
     * handler for the #-autocomplete ALONE (the create screen): an editor chip
     * must not swallow a tap there, it has to fall through and place the caret
     * (EXP-423).
     */
    val canOpen: Boolean = true,
    /**
     * EXP-892: the server-side full-text search (`issues.search` — title,
     * description AND comment bodies, stemmed) behind the locally ranked
     * rows. Null on a host that cannot be asynchronous; the menu is then
     * local-only, which is exactly what it always was.
     */
    val searchServer: (suspend (String) -> List<IssueRefTarget>)? = null,
    /**
     * #EXP-2278 (issue-ref-menu.json): every member team's issues — the `#`
     * sheet's pool ([menuSearch]) and the pills' fallback ([resolve]). Null =
     * the menu is [candidates] alone (a picker that links or relates).
     */
    val menu: IssueRefMenuPool? = null,
    /** #EXP-2278: [menu]'s server pass (`issues.search` over every member team). */
    val searchMenuServer: (suspend (String) -> List<IssueRefTarget>)? = null,
    val onOpen: (IssueRefTarget) -> Unit,
) {
    /** Uppercased identifier → target (last wins on duplicates, like the web Map). */
    private val targets: Map<String, IssueRefTarget> =
        candidates.associateBy { it.identifier.uppercase() }

    /**
     * #EXP-2278: [menu]'s identifiers; one two teams share resolves to the
     * home team first, then the sidebar order.
     */
    private val menuTargets: Map<String, IssueRefTarget> by lazy {
        val pool = menu ?: return@lazy emptyMap()
        val rank = HashMap<String, Int>()
        pool.homeTeamId?.let { rank[it] = -1 }
        pool.teams.forEachIndexed { at, team -> rank.putIfAbsent(team.id, at) }
        val map = HashMap<String, IssueRefTarget>()
        for (target in pool.targets.sortedBy { rank[it.teamId] ?: Int.MAX_VALUE }) {
            map.putIfAbsent(target.identifier.uppercase(), target)
        }
        map
    }

    /** Resolve an identifier (case-insensitive) to a visible issue, or null:
     *  the surface's own pool first, then every member team's (#EXP-2278). */
    fun resolve(identifier: String): IssueRefTarget? {
        val key = identifier.uppercase()
        return targets[key] ?: menuTargets[key]
    }

    /**
     * #EXP-2278 (issue-ref-menu.json): THE `#` sheet's rows — every member
     * team's issues ranked by the engine WITHOUT a limit, the server's
     * full-text [hits] spliced in behind, then [IssueRefMenu.arrange] (exact
     * identifier hits, the home team, the other teams, each badged with its
     * team's name) cut at the engine's default limit. Without a [menu] it is
     * [searchWith] unbadged, as before.
     */
    fun menuSearch(query: String, hits: List<IssueRefTarget>): List<IssueRefMenu.Entry<IssueRefTarget>> {
        val pool = menu ?: return searchWith(query, hits, ISSUE_REF_MENU_LIMIT).map { IssueRefMenu.Entry(it, null) }
        val local = pool.index?.rank(pool.targets, query, limit = Int.MAX_VALUE)
            ?: IssueSearch.rank(pool.targets, query, limit = Int.MAX_VALUE)
        val merged = if (hits.isEmpty()) {
            local
        } else {
            val byId = pool.targets.associateBy { it.issueId }
            IssueSearch.mergeServerHits(local, hits, limit = Int.MAX_VALUE) { hit -> byId[hit.issueId] ?: hit }
        }
        val home = pool.homeTeamId
        // A home team not (yet) among the synced teams still lists, unbadged.
        val teams = if (home != null && pool.teams.none { it.id == home }) pool.teams + IssueRefMenu.Team(home, "") else pool.teams
        return IssueRefMenu.arrange(merged, query, home, teams, ISSUE_REF_MENU_LIMIT)
            .map { if (it.badge == "") it.copy(badge = null) else it }
    }

    /**
     * The editor's `#` autocomplete, ranked by the ONE shared engine
     * (EXP-892): identifier before title before description, empty query =
     * most recently created. Web IssueRefProvider.search parity.
     */
    fun search(query: String, limit: Int = ISSUE_REF_MENU_LIMIT): List<IssueRefTarget> =
        IssueSearch.rank(candidates, query, limit = limit)

    /**
     * [search] with the server's full-text [hits] spliced in behind it: a hit
     * the local pool already holds renders as its LIVE synced row, an unsynced
     * one from the fields the hit itself carried.
     */
    fun searchWith(
        query: String,
        hits: List<IssueRefTarget>,
        limit: Int = ISSUE_REF_MENU_LIMIT,
    ): List<IssueRefTarget> {
        val local = search(query, limit)
        if (hits.isEmpty()) return local
        val byId = candidates.associateBy { it.issueId }
        return IssueSearch.mergeServerHits(local, hits, limit = limit) { hit ->
            byId[hit.issueId] ?: hit
        }
    }
}

/**
 * Rows the `#` search returns: SLOP-28 (EXP-1259 D4) dropped the menus' 6/8
 * cap, so it is the engine's DEFAULT limit on every client (`issue-search.json`).
 */
const val ISSUE_REF_MENU_LIMIT = IssueSearch.DEFAULT_LIMIT

/**
 * A synced Room issue as an autocomplete target: the chip's status glyph is
 * precomputed here (EXP-423) and the EXP-892 ranking fields ride along, so
 * every ViewModel builds the vocabulary the same way.
 */
fun issueRefTarget(issue: IssueEntity, statuses: List<ResolvedIssueStatus>, teamId: String? = null): IssueRefTarget =
    IssueRefTarget(
        issueId = issue.id,
        identifier = issue.identifier,
        title = issue.title,
        resolvedStatus = IssueStatusResolver.resolve(issue, statuses),
        description = issue.description,
        createdAt = issue.createdAt,
        updatedAt = issue.updatedAt,
        status = issue.status,
        teamId = teamId,
    )

/**
 * #EXP-2079 (agent-settings.json `assistant.chatTeams` (1)): the issues of
 * the chat teams as targets, newest-first; an identifier found in several
 * teams = the first team's in [teamIds]' order; each glyph resolves against
 * the ISSUE's own team's statuses ((6)), never the session's.
 */
fun chatTeamIssueRefTargets(
    issues: List<IssueEntity>,
    boards: List<BoardEntity>,
    statusRows: List<IssueStatusEntity>,
    teamIds: List<String>,
): List<IssueRefTarget> {
    val statuses = statusRows.groupBy { it.teamId }.mapValues { (_, rows) -> IssueStatusResolver.teamStatuses(rows) }
    val boardTeam = boards.associate { it.id to it.teamId }
    return chatTeamIssues(issues, boards, teamIds)
        .sortedByDescending { it.createdAt }
        .map { issueRefTarget(it, statuses[boardTeam[it.boardId]] ?: IssueStatusResolver.builtinDefaults, boardTeam[it.boardId]) }
}

/** [chatTeamIssueRefTargets] over the synced rows ([issues] = a screen's
 *  shared read of every issue). */
@OptIn(ExperimentalCoroutinesApi::class)
fun chatTeamIssueRefsFlow(
    dbFlow: Flow<ExponentialDatabase?>,
    teamIds: Flow<List<String>>,
    issues: Flow<List<IssueEntity>> = dbFlow.scopedQuery(emptyList()) { it.issueDao().observeAll() },
): Flow<List<IssueRefTarget>> = teamIds.flatMapLatest { ids ->
    if (ids.isEmpty()) {
        flowOf(emptyList())
    } else {
        combine(
            issues,
            dbFlow.scopedQuery(emptyList<BoardEntity>()) { it.boardDao().observeAll() },
            dbFlow.scopedQuery(emptyList<IssueStatusEntity>()) { it.issueStatusDao().observeAll() },
        ) { rows, boards, statusRows -> chatTeamIssueRefTargets(rows, boards, statusRows, ids) }
    }
}

/** #EXP-2079: `issues.search` over the chat teams, team by team in order; an
 *  identifier found in several = the first team's. */
suspend fun searchChatTeamIssueRefs(
    issuesApi: IssuesApi,
    accountId: String,
    teamIds: List<String>,
    query: String,
): List<IssueRefTarget> =
    teamIds.flatMap { team -> issuesApi.search(accountId, team, query).map(::issueRefTarget) }
        .distinctBy { it.identifier.uppercase() }

/**
 * #EXP-2278 (issue-ref-menu.json): the `#` menu's pool — every synced issue
 * of every member team (the synced teams ARE the member teams), newest-first,
 * each glyph its own team's; [teams] in sidebar order (their names badge the
 * rows); [boardTeams] places a server hit; [homeTeamId] = the surface's team
 * (the route's / the chat's first team).
 */
@Immutable
data class IssueRefMenuPool(
    val targets: List<IssueRefTarget> = emptyList(),
    val teams: List<IssueRefMenu.Team> = emptyList(),
    val boardTeams: Map<String, String> = emptyMap(),
    val homeTeamId: String? = null,
    /** #EXP-2562: [targets] held by the shared core once it has them ([issueRefMenuFlow]). */
    val index: IssueIndex<IssueRefTarget>? = null,
) {
    companion object {
        val EMPTY = IssueRefMenuPool()
    }
}

fun issueRefMenuPool(
    issues: List<IssueEntity>,
    boards: List<BoardEntity>,
    statusRows: List<IssueStatusEntity>,
    teams: List<TeamEntity>,
    homeTeamId: String?,
): IssueRefMenuPool {
    val ordered = crossTeamOrder(teams)
    val teamIds = ordered.map { it.id }.toSet()
    val statuses = statusRows.groupBy { it.teamId }.mapValues { (_, rows) -> IssueStatusResolver.teamStatuses(rows) }
    val boardTeams = boards.filter { it.teamId in teamIds }.associate { it.id to it.teamId }
    val targets = issues.filter { it.boardId in boardTeams }
        .sortedByDescending { it.createdAt }
        .map { issue ->
            val team = boardTeams.getValue(issue.boardId)
            issueRefTarget(issue, statuses[team] ?: IssueStatusResolver.builtinDefaults, team)
        }
    return IssueRefMenuPool(targets, ordered.map { IssueRefMenu.Team(it.id, it.name) }, boardTeams, homeTeamId)
}

/** [issueRefMenuPool] over the synced rows ([issues] = a screen's shared read
 *  of every issue, when it has one). */
fun issueRefMenuFlow(
    dbFlow: Flow<ExponentialDatabase?>,
    homeTeamId: Flow<String?>,
    issues: Flow<List<IssueEntity>> = dbFlow.scopedQuery(emptyList()) { it.issueDao().observeAll() },
): Flow<IssueRefMenuPool> = channelFlow {
    // #EXP-2562: one core index per collection, filled BESIDE the pools
    // (Dispatchers.Default): until it holds a pool's targets, that pool
    // ranks in Kotlin (IssueIndex.rank).
    val index = IssueIndex<IssueRefTarget>()
    val toSync = Channel<List<IssueRefTarget>>(Channel.CONFLATED)
    launch(Dispatchers.Default) { for (targets in toSync) runCatching { index.sync(targets) } }
    try {
        combine(
            issues,
            dbFlow.scopedQuery(emptyList<BoardEntity>()) { it.boardDao().observeAll() },
            dbFlow.scopedQuery(emptyList<IssueStatusEntity>()) { it.issueStatusDao().observeAll() },
            dbFlow.scopedQuery(emptyList<TeamEntity>()) { it.teamDao().observeAll() },
            homeTeamId,
        ) { rows, boards, statusRows, teams, home -> issueRefMenuPool(rows, boards, statusRows, teams, home).copy(index = index) }
            .collect { pool ->
                send(pool)
                toSync.trySend(pool.targets)
            }
    } finally {
        toSync.close()
        index.close()
    }
}

/** #EXP-2278: the `#` menu's server pass — ONE `issues.search` over every
 *  member team (`teamIds`); a hit carries its team via its board. Failures
 *  degrade to local-only. */
suspend fun searchIssueRefMenu(
    issuesApi: IssuesApi,
    accountId: String?,
    pool: IssueRefMenuPool,
    query: String,
): List<IssueRefTarget> {
    if (accountId == null) return emptyList()
    val teamIds = pool.teams.map { it.id }.ifEmpty { listOfNotNull(pool.homeTeamId) }
    if (teamIds.isEmpty()) return emptyList()
    return try {
        issuesApi.searchTeams(accountId, teamIds, query).map { issueRefTarget(it, pool.boardTeams[it.boardId]) }
    } catch (e: CancellationException) {
        throw e
    } catch (_: Exception) {
        emptyList()
    }
}

/**
 * A server full-text hit as a target — an issue this device has not synced
 * (or not yet). It carries only the anchor enum, so the glyph resolves against
 * the CONSTRUCTED builtins: a custom status row of a team we have not synced
 * is not knowable, and the builtins render the same either way. No timestamps,
 * so it ranks as the oldest row — which is moot, the merge preserves the
 * server's relevance order behind the local rows.
 */
fun issueRefTarget(hit: SearchIssueHit, teamId: String? = null): IssueRefTarget = IssueRefTarget(
    issueId = hit.id,
    identifier = hit.identifier,
    title = hit.title,
    resolvedStatus = IssueStatusResolver.resolve(
        statusId = null,
        anchor = hit.status,
        team = IssueStatusResolver.builtinDefaults,
    ),
    status = hit.status,
    teamId = teamId,
)

/**
 * Provided by screens that can resolve + navigate (issue detail covers the
 * description read view, the comment list, and every embedded editor's
 * #-autocomplete; the create screen provides it for autocomplete only); null
 * (the default) keeps every token plain text and disables the affordance.
 */
val LocalIssueRefs = compositionLocalOf<IssueRefHandler?> { null }

/**
 * EXP-760 — the steering feed also chips identifiers written WITHOUT a `#`
 * (agents narrate `EXP-758`). Provided as `true` by the session screen ONLY:
 * it is display-only, so descriptions, comments and every stored-text path
 * keep the `#IDENTIFIER` contract. Read where a composable can, then handed to
 * [annotateLine] as a parameter (it is not a composable itself).
 */
val LocalIssueRefBare = compositionLocalOf { false }

object IssueRefs {

    /**
     * A token occurrence in [findAll]'s input; `[start, end)` spans the token
     * as written. [bare] marks the `#`-less form, whose first character is a
     * letter — nothing may paint a status glyph over it or hide it.
     */
    data class Match(
        val start: Int,
        val end: Int,
        val identifier: String,
        val bare: Boolean = false,
    )

    // Mirrors ISSUE_REF_SOURCE in apps/web/src/lib/issue-refs.ts: `#` must not
    // be glued to a word or another `#` (so `foo#MET-1` / `##MET-1` don't
    // match), the identifier is `{PREFIX}-{number}`, and the match must end at
    // a token boundary (so `#MET-115-2` / `#MET-115abc` don't half-match).
    // `\\w` and `\\d` are spelled out ASCII: Android's java.util.regex is ICU, whose
    // are Unicode (`fixtures/issue-refs.json`, #EXP-1674).
    private const val HASH = "(?<![A-Za-z0-9_#])#([A-Za-z][A-Za-z0-9]*-[0-9]+)"
    private const val TAIL = "(?![A-Za-z0-9_-])"

    // Mirrors ISSUE_REF_BARE_SOURCE (EXP-760): an UPPERCASE prefix only, so
    // `utf-8` / `x86-64` / `exp-758` never chip, and not glued to a word, a
    // `#` or a `-` — `foo-EXP-1` stays text while `exp/EXP-758` chips.
    private const val BARE = "(?<![A-Za-z0-9_#-])([A-Z][A-Z0-9]*-[0-9]+)"

    private val REGEX = Regex("$HASH$TAIL")
    private val REGEX_BARE = Regex("(?:$HASH|$BARE)$TAIL")

    /**
     * All `#IDENTIFIER` tokens in [text], identifiers as written (not
     * normalized). [bare] additionally matches bare `EXP-758` tokens — the
     * steering feeds' display-only mode, never a stored-text path.
     */
    fun findAll(text: String, bare: Boolean = false): List<Match> {
        if (!bare && !text.contains('#')) return emptyList()
        val regex = if (bare) REGEX_BARE else REGEX
        return regex.findAll(text)
            .map { m ->
                // Group 1 is the `#` form, group 2 the bare one; exactly one
                // participates (the bare regex has both, the other only one).
                val hashed = m.groupValues[1]
                val identifier = if (hashed.isNotEmpty()) hashed else m.groupValues[2]
                Match(
                    m.range.first,
                    m.range.last + 1,
                    identifier,
                    bare = hashed.isEmpty(),
                )
            }
            .toList()
    }
}
