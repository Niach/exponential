package com.exponential.app.widget

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.Context
import android.util.TypedValue
import android.view.View
import android.widget.RemoteViews
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import com.exponential.app.MainActivity
import com.exponential.app.R
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.AgentDefinitionEntity
import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.DeviceEntity
import com.exponential.app.data.ownedTeamIdsFlow
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.IssueStatusEntity
import com.exponential.app.data.db.MappedRows
import com.exponential.app.data.db.PullRequestEntity
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.Chats
import com.exponential.app.domain.HomeWidgets
import com.exponential.app.domain.IssueStatusResolver
import com.exponential.app.domain.ResolvedIssueStatus
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.WidgetLinks
import com.exponential.app.ui.chats.needsYouRead
import com.exponential.app.ui.components.boardIcon
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.parseColor
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.resolvedStatusColor
import dagger.hilt.android.qualifiers.ApplicationContext
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * #EXP-1830 (home-widgets.json): the three home widgets' data and drawing.
 * Reads the ACTIVE account's database in-process, throttled behind the sync's
 * bursts (#EXP-2760: at most one redraw per 1.5 s, always the latest), and redraws every placed widget; a
 * provider callback ([draw]) redraws from the last data. The look is iOS
 * HomeWidgetViews': the card container, a header (glyph, title, muted count),
 * one-line rows `look.rowHeight` high, or one muted centred line.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@Singleton
class HomeWidgetsRefresher @Inject constructor(
    @ApplicationContext private val context: Context,
    private val auth: AuthRepository,
    holder: DatabaseHolder,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val dbFlow = accountDatabaseFlow(auth, holder)

    /** One status as a widget row draws it. */
    private data class StatusLook(val status: HomeWidgets.Status, val icon: String)

    /** Everything the three widgets read; null `me` = signed out. */
    private data class Data(
        val me: String?,
        val teams: List<TeamEntity>,
        val boards: List<BoardEntity>,
        val statuses: Map<String, StatusLook>,
        val issues: List<HomeWidgets.Issue>,
        val needsYou: List<HomeWidgets.NeedsYouInput>,
        /** #EXP-2760: the roots whose row this install could not open (no tree key). */
        val lockedRoots: Set<String>,
    )

    private val data = MutableStateFlow<Data?>(null)

    private val minuteClock: Flow<Long> = flow {
        while (true) {
            emit(System.currentTimeMillis())
            delay(60_000)
        }
    }

    /** #ERR-23: whether any widget sits on a home screen; none = no reads at all. */
    private val placed = MutableStateFlow(false)

    /** Re-checks [placed] (a provider callback: a widget placed, updated or removed). */
    fun refreshPlaced() {
        placed.value = runCatching {
            val manager = AppWidgetManager.getInstance(context)
            HomeWidgetKind.entries.any { manager.getAppWidgetIds(ComponentName(context, it.providerClass())).isNotEmpty() }
        }.getOrDefault(false)
    }

    /**
     * #ERR-23: the widgets read every issue and session of the account (the
     * Needs you fold parses every digest) once a minute and on every synced
     * write; without a placed widget that was pure heap churn, so the reads
     * run only while one is placed.
     */
    fun start() {
        refreshPlaced()
        scope.launch {
            // #EXP-2760: throttle-latest, never a debounce: the shared
            // sessions read re-emits about once a second while agents run,
            // so a 1.5 s debounce never fired while the app was open and the
            // widget kept rows answered days ago.
            placed.flatMapLatest { on -> if (on) widgetData() else flowOf(null) }
                .conflate()
                .collect {
                    data.value = it
                    if (it != null) {
                        drawAll()
                        delay(THROTTLE_MS)
                    }
                }
        }
    }

    private fun widgetData(): Flow<Data> {
        // #ERR-35: only a CHANGED session row is mapped and its digest parsed
        // again (the Chats list's #ERR-28 caches). Every pass (each synced
        // write and once a minute) re-parsed every digest: ~23 MB of garbage
        // per pass on a 4,500-session account. Made per subscription, so a
        // removed widget lets them go.
        val sessionCache = MappedRows(SessionEntity::id, SessionTree::session)
        // #ERR-35: Needs you reads cards and titles, never an agent time.
        val digestCache = Chats.DigestMessagesCache(Chats.AgentTimes.None)
        val sessions = dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeAll() }
        val issueInputs = combine(
            dbFlow.scopedQuery(emptyList<IssueEntity>()) { it.issueDao().observeAll() },
            dbFlow.scopedQuery(emptyList<BoardEntity>()) { it.boardDao().observeAll() },
            dbFlow.scopedQuery(emptyList<IssueStatusEntity>()) { it.issueStatusDao().observeAll() },
            dbFlow.scopedQuery(emptyList<TeamEntity>()) { it.teamDao().observeAll() },
        ) { issues, boards, statuses, teams -> IssueInputs(issues, boards, statuses, teams) }
        val chatInputs = combine(
            sessions,
            dbFlow.scopedQuery(emptyList<AgentDefinitionEntity>()) { it.agentDefinitionDao().observeAll() },
            dbFlow.scopedQuery(emptyList<PullRequestEntity>()) { it.pullRequestDao().observeAll() },
            ownedTeamIdsFlow(dbFlow, auth.userId),
            dbFlow.scopedQuery(emptyList<DeviceEntity>()) { it.deviceDao().observeAll() },
        ) { s, agents, prs, owned, devices -> ChatInputs(s, agents, prs, owned, devices) }
        return combine(
            issueInputs,
            chatInputs,
            combine(auth.userId, auth.token.map { it != null }.distinctUntilChanged()) { me, signedIn -> me.takeIf { signedIn } },
            minuteClock,
        ) { issues, chats, me, now -> build(issues, chats, me, now, sessionCache, digestCache) }
            .distinctUntilChanged()
    }

    private data class IssueInputs(
        val issues: List<IssueEntity>,
        val boards: List<BoardEntity>,
        val statuses: List<IssueStatusEntity>,
        val teams: List<TeamEntity>,
    )

    private data class ChatInputs(
        val sessions: List<SessionEntity>,
        val agents: List<AgentDefinitionEntity>,
        val prs: List<PullRequestEntity>,
        val owned: Set<String>,
        val devices: List<DeviceEntity>,
    )

    private fun build(
        issueInputs: IssueInputs,
        chats: ChatInputs,
        me: String?,
        now: Long,
        sessionCache: MappedRows<SessionEntity, SessionTree.Session>,
        digestCache: Chats.DigestMessagesCache,
    ): Data {
        if (me == null) return Data(null, emptyList(), emptyList(), emptyMap(), emptyList(), emptyList(), emptySet())
        val boards = issueInputs.boards.filter { it.deletedAt == null }
        val boardById = boards.associateBy { it.id }
        // Each team's statuses resolved like every issue row (glyph + colour).
        val resolvedByTeam: Map<String, List<ResolvedIssueStatus>> = issueInputs.teams.associate { team ->
            team.id to IssueStatusResolver.teamStatuses(issueInputs.statuses.filter { it.teamId == team.id })
                .ifEmpty { IssueStatusResolver.builtinDefaults }
        }
        val statuses = HashMap<String, StatusLook>()
        resolvedByTeam.values.flatten().forEach { status ->
            statuses[status.id] = StatusLook(
                HomeWidgets.Status(status.id, status.category.wire, hex(resolvedStatusColor(status)), 0.0),
                status.iconName,
            )
        }
        // The status sortOrder: the resolver's display order within a category.
        resolvedByTeam.values.forEach { list ->
            list.forEachIndexed { index, status ->
                statuses[status.id]?.let { statuses[status.id] = it.copy(status = it.status.copy(sortOrder = index.toDouble())) }
            }
        }
        val issues = issueInputs.issues.mapNotNull { issue ->
            val board = boardById[issue.boardId] ?: return@mapNotNull null
            val team = resolvedByTeam[board.teamId].orEmpty()
            val statusId = issue.statusId?.takeIf { id -> team.any { it.id == id } }
                ?: team.firstOrNull { it.builtinKey?.wire == issue.status }?.id
                ?: return@mapNotNull null
            HomeWidgets.Issue(
                id = issue.id,
                identifier = issue.identifier,
                title = issue.title,
                statusId = statusId,
                boardId = issue.boardId,
                teamId = board.teamId,
                priority = issue.priority,
                sortOrder = issue.sortOrder,
                assigneeId = issue.assigneeId,
                updatedAt = issue.updatedAt,
            )
        }
        // THE Needs you rows (the Chats page's read; a widget row names no
        // chat, so no issue links).
        val sessionRows = sessionCache.read(chats.sessions)
        val byId = digestCache.read(chats.sessions.map { it.id to it.digest })
        val messages = chats.sessions.flatMap { row -> byId[row.id].orEmpty() }
        val rows = needsYouRead(
            sessions = sessionRows,
            links = emptyList(),
            issues = emptyList(),
            messages = messages,
            definitions = chats.agents.map(SessionTree::agentDefinition),
            pullRequests = chats.prs,
            teams = issueInputs.teams,
            owned = chats.owned,
            devices = chats.devices,
            me = me,
            now = now,
        ).rows
        val needsYou = rows.map {
            HomeWidgets.NeedsYouInput(it.messageId, it.sessionId, it.rootId, it.kind.wire, it.opens.wire, it.title, it.age)
        }
        // #EXP-2760 (home-widgets.json PRIVACY): the sessions arrive OPENED
        // with this install's tree keys and RemoteViews never leave memory,
        // so a row shows its real text; only a waiting card this install
        // could not open (its digest slot `locked`) reads `copy.sealedRow`.
        val locked = messages.filter { it.locked != null }.mapTo(HashSet()) { it.id }
        val lockedRoots = rows.filter { it.messageId in locked }.mapTo(HashSet()) { it.rootId }
        return Data(me, issueInputs.teams, boards, statuses, issues, needsYou, lockedRoots)
    }

    /** Redraw every placed widget of every kind. */
    private fun drawAll() {
        val manager = AppWidgetManager.getInstance(context)
        HomeWidgetKind.entries.forEach { kind ->
            val ids = manager.getAppWidgetIds(ComponentName(context, kind.providerClass()))
            if (ids.isNotEmpty()) draw(kind, ids)
        }
    }

    /**
     * #EXP-2760: a provider update (every 30 min, often in a process the OS
     * just started): waits for the first read (at most [FIRST_READ_MS]) so it
     * draws current rows instead of nothing, then [done] (the broadcast's
     * goAsync, which keeps the process alive meanwhile).
     */
    fun update(kind: HomeWidgetKind, ids: IntArray, done: () -> Unit) {
        refreshPlaced()
        scope.launch {
            try {
                withTimeoutOrNull(FIRST_READ_MS) { data.first { it != null } }
                draw(kind, ids)
            } finally {
                done()
            }
        }
    }

    /** Draw [ids] of [kind] from the last data (a provider callback, a pick). */
    fun draw(kind: HomeWidgetKind, ids: IntArray) {
        refreshPlaced()
        val manager = AppWidgetManager.getInstance(context)
        // #EXP-2760: no read yet (a fresh process): keep what the widget shows;
        // the first read draws every placed widget.
        val current = data.value ?: return
        ids.forEach { id ->
            val views = runCatching { views(kind, id, current, manager) }.getOrNull() ?: return@forEach
            manager.updateAppWidget(id, views)
        }
    }

    // ---- content (iOS HomeWidgetContent) ----

    private data class Row(
        val key: String,
        val glyph: String,
        val tint: Color,
        val title: String,
        val trailing: String,
        val url: String,
    )

    private data class Content(
        val glyph: androidx.compose.ui.graphics.vector.ImageVector?,
        val glyphTint: Color,
        val title: String,
        val count: Int,
        val rows: List<Row>,
        val empty: String,
        val url: String,
    )

    private fun content(kind: HomeWidgetKind, id: Int, data: Data?, max: Int): Content {
        val signedOut = Content(null, Color.Transparent, "", 0, emptyList(), HomeWidgets.SIGNED_OUT, WidgetLinks.HOME)
        val me = data?.me ?: return signedOut
        return when (kind) {
            HomeWidgetKind.Board -> {
                val picked = HomeWidgetPrefs.board(context, id)
                val ordered = orderedBoards(data)
                val board = if (picked != null) data.boards.firstOrNull { it.id == picked } else ordered.firstOrNull()
                if (board == null) {
                    Content(null, Color.Transparent, HomeWidgets.BOARD_GALLERY, 0, emptyList(), HomeWidgets.EMPTY_ISSUES, WidgetLinks.HOME)
                } else {
                    val list = HomeWidgets.boardWidget(board.id, data.statuses.values.map { it.status }, data.issues, max)
                    Content(
                        boardIcon(board),
                        runCatching { parseColor(board.color) }.getOrDefault(DesignTokens.Palette.MutedForeground),
                        board.name,
                        list.count,
                        issueRows(list.rows, data),
                        HomeWidgets.EMPTY_ISSUES,
                        WidgetLinks.board(board.id),
                    )
                }
            }
            HomeWidgetKind.MyIssues -> {
                val list = HomeWidgets.myIssuesWidget(
                    me, HomeWidgetPrefs.teams(context, id), data.statuses.values.map { it.status }, data.issues, max,
                )
                Content(
                    ExpIcons.byConcept(HomeWidgets.ICON_MY_ISSUES),
                    DesignTokens.Palette.Foreground,
                    HomeWidgets.MY_ISSUES,
                    list.count,
                    issueRows(list.rows, data),
                    HomeWidgets.EMPTY_ISSUES,
                    WidgetLinks.MY_ISSUES,
                )
            }
            HomeWidgetKind.NeedsYou -> {
                val list = HomeWidgets.needsYouWidget(data.needsYou, data.lockedRoots, max)
                Content(
                    ExpIcons.byConcept(HomeWidgets.ICON_NEEDS_YOU),
                    DesignTokens.Semantic.Yellow,
                    HomeWidgets.NEEDS_YOU,
                    list.count,
                    list.rows.map { row ->
                        val opens = com.exponential.app.domain.NeedsYou.Opens.entries.firstOrNull { it.wire == row.opens }
                            ?: com.exponential.app.domain.NeedsYou.Opens.Chat
                        Row(row.messageId, row.icon, DesignTokens.Semantic.Yellow, row.title, row.age, WidgetLinks.needsYouRow(row.rootId, row.messageId, opens))
                    },
                    HomeWidgets.EMPTY_NEEDS_YOU,
                    WidgetLinks.NEEDS_YOU,
                )
            }
        }
    }

    /** Sidebar order: team order (name), then the board's sortOrder, then id. */
    private fun orderedBoards(data: Data): List<BoardEntity> {
        val teamRank = data.teams.sortedBy { it.name.lowercase() }.withIndex().associate { (i, t) -> t.id to i }
        return data.boards.sortedWith(
            compareBy<BoardEntity> { teamRank[it.teamId] ?: Int.MAX_VALUE }.thenBy { it.sortOrder }.thenBy { it.id },
        )
    }

    private fun issueRows(rows: List<HomeWidgets.IssueRow>, data: Data): List<Row> {
        val statusOf = data.issues.associate { it.id to it.statusId }
        return rows.map { row ->
            Row(
                row.id,
                statusOf[row.id]?.let { data.statuses[it]?.icon }.orEmpty(),
                runCatching { parseColor(row.statusColor) }.getOrDefault(DesignTokens.Palette.MutedForeground),
                row.title,
                row.identifier,
                WidgetLinks.issue(row.id),
            )
        }
    }

    // ---- drawing (iOS HomeWidgetView) ----

    private fun views(kind: HomeWidgetKind, id: Int, data: Data?, manager: AppWidgetManager): RemoteViews {
        val options = manager.getAppWidgetOptions(id)
        val maxHeight = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT, 0)
        val max = if (maxHeight >= LARGE_MIN_HEIGHT_DP) HomeWidgets.CAPACITY_LARGE else HomeWidgets.CAPACITY_MEDIUM
        return views(kind, id, data, max)
    }

    /**
     * The Needs you widget drawn from [needsYou] exactly as a placed one is
     * (the picture test `HomeWidgetPictureTest`), nothing read or stored.
     */
    internal fun needsYouPreview(me: String, needsYou: List<HomeWidgets.NeedsYouInput>, lockedRoots: Set<String>, max: Int): RemoteViews =
        views(HomeWidgetKind.NeedsYou, 0, Data(me, emptyList(), emptyList(), emptyMap(), emptyList(), needsYou, lockedRoots), max)

    private fun views(kind: HomeWidgetKind, id: Int, data: Data?, max: Int): RemoteViews {
        val content = content(kind, id, data, max)
        val root = RemoteViews(context.packageName, R.layout.home_widget)
        root.setOnClickPendingIntent(R.id.home_widget_root, pending(id, -1, content.url))
        root.removeAllViews(R.id.home_widget_rows)
        if (content.title.isEmpty()) {
            root.setViewVisibility(R.id.home_widget_header, View.GONE)
            root.setViewVisibility(R.id.home_widget_rows, View.GONE)
            root.setViewVisibility(R.id.home_widget_empty, View.VISIBLE)
            root.setTextViewText(R.id.home_widget_empty, content.empty)
            return root
        }
        root.setViewVisibility(R.id.home_widget_header, View.VISIBLE)
        root.setOnClickPendingIntent(R.id.home_widget_header, pending(id, -1, content.url))
        root.setTextViewText(R.id.home_widget_title, content.title)
        root.setTextViewText(R.id.home_widget_count, if (content.count > 0) "${content.count}" else "")
        val glyphPx = px(HomeWidgets.LOOK_GLYPH)
        content.glyph?.let { root.setImageViewBitmap(R.id.home_widget_glyph, WidgetGlyphs.bitmap(it, content.glyphTint, glyphPx)) }
        root.setViewVisibility(R.id.home_widget_glyph, if (content.glyph != null) View.VISIBLE else View.INVISIBLE)
        if (content.rows.isEmpty()) {
            root.setViewVisibility(R.id.home_widget_rows, View.GONE)
            root.setViewVisibility(R.id.home_widget_empty, View.VISIBLE)
            root.setTextViewText(R.id.home_widget_empty, content.empty)
            return root
        }
        root.setViewVisibility(R.id.home_widget_empty, View.GONE)
        root.setViewVisibility(R.id.home_widget_rows, View.VISIBLE)
        content.rows.forEachIndexed { index, row ->
            val rowViews = RemoteViews(context.packageName, R.layout.home_widget_row)
            (ExpIcons.byName(row.glyph) ?: ExpIcons.byConcept(row.glyph))?.let {
                rowViews.setImageViewBitmap(R.id.home_widget_row_glyph, WidgetGlyphs.bitmap(it, row.tint, glyphPx))
            }
            rowViews.setTextViewText(R.id.home_widget_row_title, row.title)
            rowViews.setTextViewText(R.id.home_widget_row_trailing, row.trailing)
            rowViews.setOnClickPendingIntent(R.id.home_widget_row, pending(id, index, row.url))
            root.addView(R.id.home_widget_rows, rowViews)
        }
        return root
    }

    /** A tap = MainActivity on [url] by THE back stack rule; one request code per widget row. */
    private fun pending(widgetId: Int, row: Int, url: String): PendingIntent = PendingIntent.getActivity(
        context,
        widgetId * 100 + row + 1,
        MainActivity.widgetIntent(context, url),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    private fun px(dp: Int): Int =
        TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, dp.toFloat(), context.resources.displayMetrics).toInt()

    private fun hex(color: Color): String = String.format("#%06X", color.toArgb() and 0xFFFFFF)

    private companion object {
        /** At most one redraw per this, always with the latest data. */
        const val THROTTLE_MS = 1_500L
        /** How long a provider update waits for the first read. */
        const val FIRST_READ_MS = 8_000L
        /** A 4x4 widget (home-widgets.json `capacity.large`). */
        const val LARGE_MIN_HEIGHT_DP = 250
    }
}
