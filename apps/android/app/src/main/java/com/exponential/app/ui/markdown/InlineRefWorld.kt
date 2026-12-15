package com.exponential.app.ui.markdown

import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalInspectionMode
import com.exponential.app.data.db.ExponentialDatabase
import com.exponential.app.domain.CiRun
import com.exponential.app.domain.InlineRefs
import com.exponential.app.domain.RepoPage
import com.exponential.app.domain.Renames
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * #EXP-2742 (inline-refs.json `world`): what the viewer has SYNCED, as THE
 * tokenizer's chips read it: issues through [IssueRefHandler], members through
 * [MentionResolver], and the surface team's sessions, boards, agents,
 * repositories, PRs and CI runs off the local DB. The painter asks on the main
 * thread, so the rows come from a process-wide memo filled off main; a miss
 * answers null (a plain link) and [InlineRefMemo.tick] repaints once it lands.
 */
internal object InlineRefMemo {
    private object Pending
    private object Missing

    private class Entry(val value: Any, val at: Long)

    private val entries = ConcurrentHashMap<String, Entry>()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** Bumped whenever a read lands: the markdown showing a link repaints. */
    val tick = MutableStateFlow(0)

    /** A row answer re-reads after this long (a PR merges, a run finishes). */
    private const val FRESH_MS = 20_000L

    @Suppress("UNCHECKED_CAST")
    fun <T : Any> get(key: String, db: ExponentialDatabase, load: suspend (ExponentialDatabase) -> T?): T? {
        val now = System.currentTimeMillis()
        val hit = entries[key]
        val stale = hit == null || (hit.value !== Pending && now - hit.at > FRESH_MS)
        if (stale) {
            // Keep the old answer showing while it reloads.
            entries[key] = Entry(if (hit == null || hit.value === Missing) Pending else hit.value, now)
            scope.launch {
                val value: Any = runCatching { load(db) }.getOrNull() ?: Missing
                val before = entries[key]?.value
                entries[key] = Entry(value, System.currentTimeMillis())
                if (before != value) tick.value += 1
            }
        }
        val value = (if (hit == null) entries[key] else hit)?.value
        return if (value === Pending || value === Missing || value == null) null else value as T
    }
}

/** A styleguide capture's own team and world (no DB, no Hilt). */
data class InlineRefSpecimen(val team: String, val world: InlineRefs.World)

/** #EXP-2742: a capture-only specimen's world; null = the synced rows. */
val LocalInlineRefSpecimen = compositionLocalOf<InlineRefSpecimen?> { null }

/** The world over one account's DB, team [teamId] (the chat's [teamIds]). */
internal class SyncedInlineRefWorld(
    private val accountId: String,
    private val db: ExponentialDatabase?,
    private val teamId: String?,
    private val teamIds: List<String>,
    private val issueRefs: IssueRefHandler?,
    private val mentions: MentionResolver?,
) : InlineRefs.World() {
    private fun <T : Any> memo(key: String, load: suspend (ExponentialDatabase) -> T?): T? {
        val db = db ?: return null
        return InlineRefMemo.get("$accountId/$teamId/$key", db, load)
    }

    override fun issue(identifier: String) =
        issueRefs?.resolve(identifier)?.let { InlineRefs.IssueRow(it.identifier, it.title) }

    override fun member(email: String) = mentions?.resolve(email)?.name

    override fun session(id: String): String? = memo("session/$id") { db ->
        // #EXP-2744: an ended child is not synced up front: load it by id.
        (db.sessionDao().getById(id) ?: com.exponential.app.data.electric.SessionRows.shared?.ensure(accountId, id))
            ?.takeIf { it.teamId in teamIds || it.teamId == teamId }?.let { it.title.orEmpty() }
    }

    /** The team's boards (#EXP-2767: their previous slugs and prefixes are aliases). */
    private fun boards(): List<com.exponential.app.data.db.BoardEntity> = teamId?.let { team ->
        memo("boards") { db -> db.boardDao().observeByTeam(team).first() }
    }.orEmpty()

    override fun board(slug: String): String? {
        val boards = boards()
        val id = Renames.boardForSlug(slug, boards.map { Renames.SlugHolder(it.id, it.slug, it.previousSlugs) })
        return boards.firstOrNull { it.id == id }?.name
    }

    override fun boardPrefixes(): List<Renames.PrefixHolder> =
        boards().map { Renames.PrefixHolder(it.prefix, it.previousPrefixes) }

    override fun agent(id: String): String? = memo("agent/$id") { db ->
        db.agentDefinitionDao().getById(id)?.takeIf { it.teamId in teamIds || it.teamId == teamId }?.name
    }

    override fun repos(): List<RepoPage.LinkRepo> = teamId?.let { team ->
        memo("repos") { db ->
            db.repositoryDao().observeByTeam(team).first().map { RepoPage.LinkRepo(it.slug, it.fullName, it.provider, it.id) }
        }
    }.orEmpty()

    override fun pull(repo: RepoPage.LinkRepo, number: Int): InlineRefs.PullRow? {
        val team = teamId ?: return null
        val repoId = repo.id ?: return null
        return memo("pull/$repoId/$number") { db ->
            db.pullRequestDao().observeByTeam(team).first()
                .firstOrNull { it.repositoryId == repoId && it.number == number }
                ?.let { InlineRefs.PullRow(it.title, it.state) }
        }
    }

    /** A run with its jobs (a job link names its run). */
    private class RunRef(val run: InlineRefs.CiRunRow, val jobs: Map<String, InlineRefs.CiJobRow>)

    private fun run(id: String): RunRef? {
        val team = teamId ?: return null
        return memo("ci/$id") { db ->
            val row = db.ciRunDao().getById(id)?.takeIf { it.teamId == team } ?: return@memo null
            val jobs = db.ciJobDao().observeByRun(id).first()
            val status = CiRun.runStatus(row.state, jobs.map { it.status to it.conclusion }, row.conclusion).first
            RunRef(
                InlineRefs.CiRunRow(row.name, row.number ?: 0, status.wire),
                jobs.associate { it.id to InlineRefs.CiJobRow(it.runId, it.check, CiRun.jobStatus(it.status, it.conclusion).wire) },
            )
        }
    }

    /** The runs asked so far: their jobs answer [ciJob] (linkChip asks the run first). */
    private val runs = HashMap<String, RunRef>()

    override fun ciRun(id: String): InlineRefs.CiRunRow? = run(id)?.also { runs[id] = it }?.run

    override fun ciJob(id: String): InlineRefs.CiJobRow? = runs.values.firstNotNullOfOrNull { it.jobs[id] }
}

/**
 * #EXP-2742: the world a read-only Markdown's chips read (null [handler] =
 * no team: links stay plain). [rows] false = the text names no `~/` or app
 * link, so no row is read.
 */
@Composable
internal fun rememberInlineRefWorld(
    handler: AppLinkHandler?,
    issueRefs: IssueRefHandler?,
    mentions: MentionResolver?,
    rows: Boolean,
): InlineRefs.World {
    LocalInlineRefSpecimen.current?.let { return it.world }
    if (!rows || handler == null || LocalInspectionMode.current) {
        return remember(issueRefs, mentions) { SyncedInlineRefWorld("", null, null, emptyList(), issueRefs, mentions) }
    }
    val context = LocalContext.current
    val entryPoint = remember(context) { runCatching { appLinksEntryPointOf(context) }.getOrNull() }
    val defaultAccountId by (entryPoint?.authRepository()?.defaultAccountId ?: MutableStateFlow(null)).collectAsState()
    // #EXP-2782: the screen's own server (no active account), else the default.
    val accountId = com.exponential.app.data.auth.LocalScreenAccount.current ?: defaultAccountId
    // Repaint when a read lands.
    val tick by InlineRefMemo.tick.collectAsState()
    val account = accountId
    val db = remember(entryPoint, account) {
        account?.let { a -> runCatching { entryPoint?.databaseHolder()?.database(a) }.getOrNull() }
    }
    return remember(account, db, handler.teamId, handler.teamIds, issueRefs, mentions, tick) {
        SyncedInlineRefWorld(account.orEmpty(), db, handler.teamId, handler.teamIds, issueRefs, mentions)
    }
}
