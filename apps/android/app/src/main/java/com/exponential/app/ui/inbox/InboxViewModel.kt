package com.exponential.app.ui.inbox

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.NotificationsApi
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.NotificationEntity
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.InboxRoute
import com.exponential.app.ui.components.FailedAction
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.shareIn
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOn

data class InboxGroup(
    val issue: IssueEntity,
    // Newest first (the DAO orders created_at DESC and grouping preserves it).
    val notifications: List<NotificationEntity>,
    val unread: Int,
) {
    /** The newest notification — drives the row's icon, sentence, and time. */
    val latest: NotificationEntity get() = notifications.first()

    /** EXP-933: the latest is an agent's message about this issue — the row
     *  opens the issue's Results face (the run's report), not its Issue face. */
    val opensResults: Boolean get() = latest.type == DomainContract.notificationTypeAgentMessage
}

/**
 * One merged stream (web/iOS/desktop parity): issue groups and the issue-less
 * message rows interleaved newest-first by each entry's latest notification.
 * SLOP-4: a reporter's reply (`reporter_reply`) is issue-scoped, so it groups
 * under its issue like `issue_comment` — there is no Support entry any more.
 */
sealed interface InboxEntry {
    val unread: Int

    /** Stable list key, mirroring the web/iOS `issue:`/`message:` key form. */
    val key: String

    data class Issue(val group: InboxGroup) : InboxEntry {
        override val unread: Int get() = group.unread
        override val key: String get() = "issue:${group.issue.id}"
    }

    /**
     * One agent message (EXP-801): an issue-less `agent_message` row is its
     * own entry — never bundled, each is a distinct thing someone's agent
     * said. Tapping marks it read and, #EXP-1456, opens the session it names
     * (an Assistant's decision, an @mention); without one it only marks read.
     * `teamName` resolves the row's synced team (null when unknown).
     */
    data class Message(val notification: NotificationEntity, val teamName: String?) : InboxEntry {
        override val unread: Int get() = if (notification.readAt == null) 1 else 0
        override val key: String get() = "message:${notification.id}"

        /** The session to open (fixtures/inbox-route.json), or null. */
        val sessionId: String? get() = notification.sessionTarget()

        /** #VAPP-356: the app screen to open (an app's own notification), or null. */
        val app: InboxRoute.AppTarget?
            get() = (
                InboxRoute.inboxRowTarget(
                    notification.type,
                    notification.issueId,
                    notification.sessionId,
                    app = InboxRoute.appTarget(notification.appId, notification.appScreen, notification.appParams),
                ) as? InboxRoute.RowTarget.App
                )?.app
    }

    /**
     * One blocked coding run (EXP-980): an issue-less `session_blocked` row,
     * its own entry like an agent message. Tapping marks it read AND opens the
     * run; a row whose `session_id` is NULL (the run was pruned) still
     * renders, and its tap only marks read.
     */
    data class Session(val notification: NotificationEntity, val teamName: String?) : InboxEntry {
        override val unread: Int get() = if (notification.readAt == null) 1 else 0
        override val key: String get() = "session:${notification.id}"

        /** The run to open, or null once it is gone. */
        val sessionId: String? get() = notification.sessionTarget()
    }

    /**
     * One lost agent login (#EXP-1534): an issue-less, TEAM-LESS
     * `agent_signed_out` row, its own entry like a wall (the same row). It
     * belongs to the viewer, so it lists in every team's inbox. Tapping marks
     * it read AND opens its device's settings; a row whose device was removed
     * (`device_id` NULL) only marks read.
     */
    data class Device(val notification: NotificationEntity) : InboxEntry {
        override val unread: Int get() = if (notification.readAt == null) 1 else 0
        override val key: String get() = "device:${notification.id}"

        /** The `devices` row whose settings open, or null once it is gone. */
        val deviceId: String?
            get() = (
                InboxRoute.inboxRowTarget(notification.type, notification.issueId, notification.sessionId, notification.deviceId)
                    as? InboxRoute.RowTarget.Device
                )?.deviceId
    }
}

/** #EXP-1456: the session an issue-less row opens, by the ONE inbox-route rule. */
private fun NotificationEntity.sessionTarget(): String? =
    (InboxRoute.inboxRowTarget(type, issueId, sessionId) as? InboxRoute.RowTarget.Session)?.sessionId

data class InboxState(
    val entries: List<InboxEntry> = emptyList(),
    val totalUnread: Int = 0,
    /** False until the local rows first land (EXP-1275: skeleton, not "All caught up"). */
    val loaded: Boolean = false,
)

/** First-seen registry key: one namespace across every entry kind. */
private sealed interface GroupKey {
    data class Issue(val issueId: String) : GroupKey
    data class Message(val notificationId: String) : GroupKey
    data class Session(val notificationId: String) : GroupKey
    data class Device(val notificationId: String) : GroupKey
}

/**
 * Pure grouping core, extracted so unit tests can drive it directly.
 * `notifications` arrives newest-first (DAO orders created_at DESC); ONE
 * LinkedHashMap across every entry kind keeps that order, so each group's
 * first element is its latest notification and the entries interleave by
 * latest activity (web `inbox-view.tsx` sorts all groups together).
 */
internal fun buildInboxState(
    notifications: List<NotificationEntity>,
    issues: List<IssueEntity>,
    teams: List<TeamEntity>,
    /** web/iOS parity: a row names its team only on the every-team stream of
     *  a member of several teams (a row of a
     *  team none of [teams] name, the Assistant's personal team, says none). */
    labelTeams: Boolean = true,
): InboxState {
    val issueMap = issues.associateBy { it.id }
    val teamMap = if (labelTeams) teams.associateBy { it.id } else emptyMap()
    val byKey = LinkedHashMap<GroupKey, MutableList<NotificationEntity>>()
    for (n in notifications) {
        val iid = n.issueId
        val key = if (iid == null) {
            // Issue-less rows are an agent's message (`agent_message`,
            // EXP-801), a blocked coding run (`session_blocked`, EXP-980) or a
            // lost agent login (`agent_signed_out`, #EXP-1534), one entry
            // each; anything else without an issue is dropped.
            when (n.type) {
                DomainContract.notificationTypeAgentMessage -> GroupKey.Message(n.id)
                DomainContract.notificationTypeSessionBlocked -> GroupKey.Session(n.id)
                DomainContract.notificationTypeAgentSignedOut -> GroupKey.Device(n.id)
                else -> continue
            }
        } else {
            if (!issueMap.containsKey(iid)) continue
            GroupKey.Issue(iid)
        }
        byKey.getOrPut(key) { mutableListOf() }.add(n)
    }
    val entries = byKey.map { (key, ns) ->
        val unread = ns.count { it.readAt == null }
        when (key) {
            is GroupKey.Issue -> InboxEntry.Issue(
                InboxGroup(issueMap.getValue(key.issueId), ns, unread),
            )
            is GroupKey.Message -> InboxEntry.Message(
                notification = ns.single(),
                teamName = ns.single().teamId?.let { teamMap[it]?.name },
            )
            is GroupKey.Session -> InboxEntry.Session(
                notification = ns.single(),
                teamName = ns.single().teamId?.let { teamMap[it]?.name },
            )
            // Team-less: no team name beside it.
            is GroupKey.Device -> InboxEntry.Device(notification = ns.single())
        }
    }
    return InboxState(entries = entries, totalUnread = entries.sumOf { it.unread }, loaded = true)
}

/** The inbox circle's count (#EXP-2109: every member team): the unread rows
 *  the inbox PAGE shows, counted the way the page counts them, so the two
 *  never disagree. */
internal fun inboxUnread(
    notifications: List<NotificationEntity>,
    issues: List<IssueEntity>,
): Int = buildInboxState(notifications, issues, emptyList()).totalUnread

@OptIn(ExperimentalCoroutinesApi::class)
@HiltViewModel
class InboxViewModel @Inject constructor(
    private val auth: AuthRepository,
    private val holder: DatabaseHolder,
    private val notificationsApi: NotificationsApi,
) : ViewModel() {
    /** One server's inbox rows (#EXP-2782: the inbox shows every server). */
    private class AccountRows(
        val accountId: String,
        val notifications: List<NotificationEntity>,
        val issues: List<IssueEntity>,
        val teams: List<TeamEntity>,
    )

    // #EXP-2782: no active account: every signed-in server's rows, together.
    // The notifications shape is already scoped to the signed-in user
    // server-side; each server knows the viewer by its own user id.
    private val perAccount: Flow<List<AccountRows>> = auth.accounts
        .map { accounts -> accounts.filter { it.token != null && it.userId != null }.map { it.id to it.userId!! } }
        .distinctUntilChanged()
        .flatMapLatest { signedIn ->
            if (signedIn.isEmpty()) {
                flowOf(emptyList())
            } else {
                combine(
                    signedIn.map { (accountId, userId) ->
                        val db = holder.database(forAccountId = accountId)
                        combine(
                            db.notificationDao().observeByUser(userId),
                            db.issueDao().observeAllBrief(),
                            // Teams resolve the issue-less rows' team names.
                            db.teamDao().observeAll(),
                        ) { notifications, issues, teams -> AccountRows(accountId, notifications, issues, teams) }
                            .catch { e -> if (com.exponential.app.data.db.isClosedDatabase(db, e)) emit(AccountRows(accountId, emptyList(), emptyList(), emptyList())) else throw e }
                    },
                ) { it.toList() }
            }
        }
        .flowOn(Dispatchers.Default)
        .shareIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), replay = 1)

    /** Which server each notification, issue, session and device row is on. */
    private val owners: StateFlow<Map<String, String>> = perAccount.map { all ->
        buildMap {
            for (rows in all) {
                for (n in rows.notifications) {
                    put(n.id, rows.accountId)
                    n.issueId?.let { put(it, rows.accountId) }
                    n.sessionId?.let { put(it, rows.accountId) }
                    n.deviceId?.let { put(it, rows.accountId) }
                    n.appId?.let { put(it, rows.accountId) }
                }
            }
        }
    }.stateIn(viewModelScope, SharingStarted.Eagerly, emptyMap())

    /** The server a row's id (a notification, its issue, session or device) is on. */
    fun accountOf(id: String): String? = owners.value[id]

    val state: StateFlow<InboxState> = perAccount.map { all ->
        val teams = all.flatMap { it.teams }
        buildInboxState(
            notifications = all.flatMap { it.notifications }.sortedByDescending { it.createdAt },
            issues = all.flatMap { it.issues },
            teams = teams,
            labelTeams = teams.size > 1,
        )
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), InboxState())

    fun markGroupRead(group: InboxGroup) = markRead(group.notifications)

    /**
     * Tap on an agent message (EXP-801), a blocked run (EXP-980) or a lost
     * login (#EXP-1534): mark that one row read. The caller ALSO opens the
     * row's session (#EXP-1456) or device when it names one.
     */
    fun markMessageRead(notification: NotificationEntity) = markRead(listOf(notification))

    private fun markRead(notifications: List<NotificationEntity>) {
        viewModelScope.launch {
            notifications.filter { it.readAt == null }.forEach {
                val accountId = accountOf(it.id) ?: return@forEach
                runCatching { notificationsApi.markRead(accountId, it.id) }
            }
        }
    }

    /** Mark all read = every team's rows on every server (`notifications.markAllRead()`). */
    fun markAllRead() {
        viewModelScope.launch {
            try {
                val accounts = owners.value.values.toSet()
                for (accountId in accounts) notificationsApi.markAllRead(accountId, null)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                // FEED-79: the failed-action toast; Retry re-runs it (idempotent).
                _failure.value = FailedAction("mark", "all read", trpcErrorMessage(t, ""), retry = ::markAllRead)
            }
        }
    }

    private val _failure = MutableStateFlow<FailedAction?>(null)
    /** A failed Mark all read, raised once as an error toast. */
    val failure: StateFlow<FailedAction?> = _failure

    fun clearFailure() {
        _failure.value = null
    }
}
