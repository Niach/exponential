package com.exponential.app.data.ci

import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.CiJobRunRow
import com.exponential.app.data.db.CiJobPageRow
import com.exponential.app.data.db.CiRunEntity
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.ExponentialDatabase
import com.exponential.app.data.db.MergeTrainEntity
import com.exponential.app.data.db.MergeTrainEventEntity
import com.exponential.app.data.db.PullRequestEntity
import com.exponential.app.data.db.RepositoryEntity
import com.exponential.app.data.db.UserEntity
import com.exponential.app.data.db.allAccountsQuery
import com.exponential.app.data.db.perAccountQuery
import com.exponential.app.data.db.signedInAccountIds
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.CiPage
import com.exponential.app.domain.PrChecks
import com.exponential.app.domain.NavBadges
import java.time.Instant
import java.time.ZoneOffset
import java.time.temporal.ChronoUnit
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

/**
 * #EXP-2172 (ci-page.json DATA): the CI page's synced inputs across every
 * member team: `ci_runs` + `ci_jobs` (ours and GitHub Actions), the pull
 * requests, the runs' authors and (#EXP-2214) the repositories shape (names,
 * default branches), the merge queue's runs and its history. The clock is
 * the screen's. [badge] = nav-badges.json destination `ci` ([CiPage.runningJobs], the running jobs),
 * the value the phones' More menu shows on its CI entry.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@Singleton
class CiPageSource @Inject constructor(
    private val auth: AuthRepository,
    private val holder: DatabaseHolder,
) {
    /**
     * #EXP-2782 (no active account): the page reads every signed-in server
     * (ids are uuids, the rows never collide); [accountOf] names the server a
     * run, a pull request or a PR's chat came from, so it opens there.
     */
    @Volatile
    private var owners: Map<String, String> = emptyMap()
    @Volatile
    private var runOwners: Map<String, String> = emptyMap()
    @Volatile
    private var prOwners: Map<String, String> = emptyMap()

    /** The server a run, pull request or PR chat id came from (null = unknown: the default). */
    fun accountOf(id: String): String? = owners[id]

    private fun <T> all(query: (ExponentialDatabase) -> Flow<List<T>>): Flow<List<T>> = allAccountsQuery(auth, holder, query)

    private val runsAcross: Flow<List<CiRunEntity>> =
        perAccountQuery(auth, holder) { it.ciRunDao().observeForPage(ciPageSinceDay()) }.map { parts ->
            runOwners = ciOwners(parts) { listOf(it.id) }
            owners = runOwners + prOwners
            parts.flatMap { it.second }
        }

    private val prsAcross: Flow<List<PullRequestEntity>> =
        perAccountQuery(auth, holder) { it.pullRequestDao().observeAll() }.map { parts ->
            prOwners = ciOwners(parts) { listOfNotNull(it.id, it.rootSessionId) }
            owners = runOwners + prOwners
            parts.flatMap { it.second }
        }

    private data class Rows(
        val runs: List<CiRunEntity>,
        val jobs: List<CiJobPageRow>,
        val prs: List<PullRequestEntity>,
        val users: List<UserEntity>,
        val repos: List<RepositoryEntity> = emptyList(),
        val trains: List<MergeTrainEntity> = emptyList(),
        val events: List<MergeTrainEventEntity> = emptyList(),
    )

    /** Every input but `now`. */
    val input: Flow<CiPage.Input> = combine(
        runsAcross,
        all { it.ciJobDao().observeForPage(ciPageSinceDay()) },
        prsAcross,
        all { it.userDao().observeAll() },
    ) { runs, jobs, prs, users -> Rows(runs, jobs, prs, users.distinctBy { it.id }) }
        .combine(all { it.repositoryDao().observeAll() }) { rows, repos -> rows.copy(repos = repos) }
        .combine(all { it.mergeTrainDao().observeAll() }) { rows, trains -> rows.copy(trains = trains) }
        .combine(all { it.mergeTrainEventDao().observeAll() }) { rows, events -> rows.copy(events = events) }
        .map(::toInput)
        .flowOn(Dispatchers.Default)

    /** nav-badges.json destination `ci` (#EXP-2665 `ciRunningJobs`: the
     *  in-progress jobs of the pending runs, muted; no clock needed).
     *  #EXP-2722: counted in SQL ([ciBadgeOf]); AppNavHost builds it at
     *  startup, so it never reads job rows. */
    val badge: Flow<NavBadges.Badge> = signedInAccountIds(auth).flatMapLatest { ids ->
        if (ids.isEmpty()) {
            flowOf(NavBadges.NONE)
        } else {
            combine(ids.map { id -> flowOf(holder.database(forAccountId = id)).scopedQuery(NavBadges.NONE) { ciBadgeOf(it) } }) {
                NavBadges.sumBadges(it.toList())
            }
        }
    }.distinctUntilChanged().flowOn(Dispatchers.Default)

    // #EXP-2452: an unchanged synced row keeps its page row's instance across
    // emissions, so the CI page's CiPage.Index sends the core only the rows
    // that changed.
    private val runRows = RowMemo(CiRunEntity::id) { it.toPageRun() }
    private val jobRows = RowMemo(CiJobPageRow::id) { it.toPageJob() }
    private val repoRows = RowMemo(RepositoryEntity::id) { it.toPageRepo() }
    private val prRows = RowMemo(PullRequestEntity::id) { it.toPagePr() }
    private val trainRows = RowMemo(MergeTrainEntity::id) { it.toPageTrain() }
    private val eventRows = RowMemo(MergeTrainEventEntity::id) { it.toPageTrainEvent() }
    private val userRows = RowMemo(UserEntity::id) { CiPage.User(it.id, it.name?.takeIf(String::isNotBlank) ?: it.email, it.image) }

    private fun toInput(rows: Rows): CiPage.Input = CiPage.Input(
        runs = runRows.of(rows.runs),
        jobs = jobRows.of(rows.jobs),
        repos = repoRows.of(rows.repos),
        pullRequests = prRows.of(rows.prs),
        trains = trainRows.of(rows.trains),
        trainEvents = eventRows.of(rows.events),
        // Only the people a run names (its author).
        users = rows.runs.mapNotNull { it.createdByUserId }.toSet().let { ids ->
            userRows.of(rows.users.filter { it.id in ids })
        },
    )
}

/** #EXP-2782: each id [ids] names in the per-server rows → its server. */
internal fun <T> ciOwners(parts: List<Pair<String, List<T>>>, ids: (T) -> List<String>): Map<String, String> {
    val out = HashMap<String, String>()
    parts.forEach { (account, rows) -> rows.forEach { row -> ids(row).forEach { out.putIfAbsent(it, account) } } }
    return out
}

/** #EXP-2722: the CI badge's value from ONE SQL count (the in-progress
 *  jobs of the pending runs), never the jobs table read into memory. */
internal fun ciBadgeOf(db: ExponentialDatabase): Flow<NavBadges.Badge> =
    db.ciJobDao().observeRunningCount().map { NavBadges.badge(it, attention = false) }

/** ci-page.json `limits.recentDays` (14) + one day: the page's SQL window
 *  ([com.exponential.app.data.db.CiRunDao.observeForPage]); the core then
 *  windows exactly. */
internal const val CI_PAGE_WINDOW_DAYS = 15L

/** The window's first day (`yyyy-MM-dd`, UTC), read when the page subscribes. */
internal fun ciPageSinceDay(now: Instant = Instant.now()): String =
    now.minus(CI_PAGE_WINDOW_DAYS, ChronoUnit.DAYS).atOffset(ZoneOffset.UTC).toLocalDate().toString()

/** #EXP-2452: [of] maps a synced table to page rows, reusing the previous
 *  row of an entity that did not change (data class equality). */
private class RowMemo<E : Any, R>(private val key: (E) -> String, private val map: (E) -> R) {
    private var held = HashMap<String, Pair<E, R>>()

    @Synchronized
    fun of(entities: List<E>): List<R> {
        val next = HashMap<String, Pair<E, R>>(entities.size * 2)
        val rows = entities.map { entity ->
            val id = key(entity)
            val kept = held[id]?.takeIf { it.first == entity } ?: (entity to map(entity))
            next[id] = kept
            kept.second
        }
        held = next
        return rows
    }
}

internal fun CiRunEntity.toPageRun(): CiPage.Run = CiPage.Run(
    id = id,
    repositoryId = repositoryId,
    number = number ?: 0,
    name = name,
    sha = sha,
    ref = ref,
    trigger = trigger,
    state = state,
    pullRequestId = pullRequestId,
    createdByUserId = createdByUserId,
    provider = provider,
    startedAt = startedAt,
    completedAt = completedAt,
    createdAt = createdAt,
    title = title,
    mergeTrainId = mergeTrainId,
    conclusion = conclusion,
)

/** #EXP-2214: the synced repositories row (the default branch = its override, else GitHub's). */
internal fun RepositoryEntity.toPageRepo(): CiPage.Repo =
    CiPage.Repo(id, fullName, defaultBranchOverride?.takeIf { it.isNotBlank() } ?: defaultBranch.takeIf { it.isNotBlank() })

internal fun PullRequestEntity.toPagePr(): CiPage.Pr = CiPage.Pr(
    id = id,
    number = number ?: 0,
    title = title.orEmpty(),
    repositoryId = repositoryId,
    rootSessionId = rootSessionId,
    base = base,
    state = state,
    mergeState = mergeState,
    mergeWait = mergeWait,
    mergeHold = mergeHold,
    mergeNow = mergeNow,
    mergeAttempts = mergeAttempts ?: 0,
    mergePosition = mergePosition,
    mergeTrainId = mergeTrainId,
    first = checksFirstAt?.let { PrChecks.First(checksFirstBy) },
)

private val lenient = Json { ignoreUnknownKeys = true }

/** A jsonb array of strings (JSON text), lenient: anything else = empty. */
private fun strings(text: String?): List<String> =
    runCatching { lenient.parseToJsonElement(text ?: "[]") as? JsonArray }.getOrNull()
        ?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull }.orEmpty()

private fun nested(text: String?): JsonArray? = runCatching { lenient.parseToJsonElement(text ?: "[]") as? JsonArray }.getOrNull()

internal fun MergeTrainEntity.toPageTrain(): CiPage.Train = CiPage.Train(
    id = id,
    repositoryId = repositoryId,
    base = base,
    baseSha = baseSha,
    units = nested(units).orEmpty().map { unit -> (unit as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.contentOrNull } },
    state = state,
    attempt = attempt ?: 0,
    bisectOf = bisectOf,
    pending = nested(pending).orEmpty().map { half ->
        (half as? JsonArray).orEmpty().map { unit -> (unit as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.contentOrNull } }
    },
    untested = untested,
    testedSha = testedSha,
    createdAt = createdAt,
    finishedAt = finishedAt,
)

internal fun MergeTrainEventEntity.toPageTrainEvent(): CiPage.TrainEvent = CiPage.TrainEvent(
    id = id,
    repositoryId = repositoryId,
    pullRequestId = pullRequestId,
    mergeTrainId = mergeTrainId,
    kind = kind,
    base = base,
    attempt = attempt ?: 0,
    reason = reason,
    checks = strings(checks),
    ciJobId = ciJobId,
    jobUrl = jobUrl,
    files = strings(files),
    sha = sha,
    byUserId = byUserId,
    createdAt = createdAt,
)

internal fun CiJobPageRow.toPageJob(): CiPage.Job = CiPage.Job(
    id = id,
    runId = runId,
    check = check,
    status = status,
    conclusion = conclusion,
    runsOn = strings(runsOn),
    runnerDeviceId = runnerDeviceId,
    provider = provider,
)

/** The run page's jobs (one run's rows, [com.exponential.app.data.db.CiJobDao.observeByRun]). */
internal fun CiJobRunRow.toPageJob(): CiPage.Job = CiPage.Job(
    id = id,
    runId = runId,
    check = check,
    status = status,
    conclusion = conclusion,
    runsOn = strings(runsOn),
    runnerDeviceId = runnerDeviceId,
    provider = provider,
)
