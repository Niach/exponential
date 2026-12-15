package com.exponential.app.data.electric

import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.os.SystemClock
import androidx.room.withTransaction
import kotlinx.coroutines.cancelAndJoin
import androidx.sqlite.db.SupportSQLiteDatabase
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.SessionInvalidator
import com.exponential.app.domain.TeamLeave
import com.exponential.app.data.db.AgentDefinitionEntity
import com.exponential.app.data.db.AppEntity
import com.exponential.app.data.db.AppVersionEntity
import com.exponential.app.data.db.AppRecordEntity
import com.exponential.app.data.db.EventEntity
import com.exponential.app.data.db.PromptEntity
import com.exponential.app.data.db.SkillEntity
import com.exponential.app.data.db.DesignSystemDefaultEntity
import com.exponential.app.data.db.DesignSystemEntity
import com.exponential.app.data.db.DesignSystemVersionEntity
import com.exponential.app.data.db.RepositoryEntity
import com.exponential.app.data.db.SidebarLayoutEntity
import com.exponential.app.data.db.AttachmentEntity
import com.exponential.app.data.db.CommentEntity
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.CloudDeviceEntity
import com.exponential.app.data.db.DeviceEntity
import com.exponential.app.data.db.DeviceWorktreeEntity
import com.exponential.app.data.db.ExponentialDatabase
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.IssueEventEntity
import com.exponential.app.data.db.IssueLabelEntity
import com.exponential.app.data.db.IssueRelationEntity
import com.exponential.app.data.db.IssueStatusEntity
import com.exponential.app.data.db.IssueSubscriberEntity
import com.exponential.app.data.db.LabelEntity
import com.exponential.app.data.db.NotificationEntity
import com.exponential.app.data.db.IssueDraftEntity
import com.exponential.app.data.db.ComposerDraftEntity
import com.exponential.app.data.db.MessageEntity
import com.exponential.app.data.db.PullRequestCheckEntity
import com.exponential.app.data.db.CiJobEntity
import com.exponential.app.data.db.MergeTrainEntity
import com.exponential.app.data.db.MergeTrainEventEntity
import com.exponential.app.data.db.CiRunEntity
import com.exponential.app.data.db.PullRequestEntity
import com.exponential.app.data.db.PullRequestIssueEntity
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.SessionIssueEntity
import com.exponential.app.data.db.SessionReadEntity
import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.UserEntity
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.data.db.TeamInviteEntity
import com.exponential.app.data.db.TeamMemberEntity
import dagger.hilt.android.qualifiers.ApplicationContext
import io.ktor.client.HttpClient
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import okhttp3.ConnectionPool
import kotlinx.serialization.KSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject

/// Multi-account sync orchestrator. Maintains one set of 20 shape jobs per
/// signed-in account; each pipeline writes to that account's per-account Room
/// instance (`exponential-<accountId>-v2.db`). Sign-out on one account cancels
/// just that pipeline; other accounts keep syncing.
@Singleton
class SyncManager @Inject constructor(
    private val auth: AuthRepository,
    private val databaseHolder: DatabaseHolder,
    private val client: HttpClient,
    private val json: Json,
    private val stats: SyncStats,
    // EXP-533: the aggregate per-account poll health behind the offline
    // banner. Fed from the same reporter that feeds [stats], cleared wherever
    // an account's stats are.
    private val health: SyncHealthTracker,
    private val sessionInvalidator: SessionInvalidator,
    // The pool every HTTP client shares (EXP-656) — evicted on the way back to
    // the foreground so the resumed polls can't ride a socket the radio killed
    // while we were away. See [setForeground].
    private val connectionPool: ConnectionPool,
    // #EXP-2744: the child sessions' subset reads (SessionRows.kt).
    private val sessionRows: SessionRows,
    @ApplicationContext private val context: Context,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val lock = Any()

    /** One account's 20 shape loops, plus the clients a [kick] has to reach
     *  and the tables they write ([forgetTeam]). */
    private class Pipeline(val jobs: List<Job>, val clients: List<ShapeClient<*>>, val tables: List<String>)

    private val pipelines = mutableMapOf<String, Pipeline>()

    // elapsedRealtime of the last kick that actually went out (0 = none yet).
    // The "Syncing…" chip measures shape freshness against this.
    private val _lastKickAt = MutableStateFlow(0L)
    val lastKickAt: StateFlow<Long> = _lastKickAt.asStateFlow()

    // App-lifecycle gate (REV2-38), threaded into every ShapeClient: 20 shape
    // loops PER signed-in account must not keep long-polling for a process the
    // user can't see (Android caches backgrounded processes and only freezes
    // them ~10min later on 12+, OEM-configurable, never below it). Starts
    // CLOSED — a process spun up headlessly by an FCM push has no foreground at
    // all and must not start polling; ExponentialApp's ProcessLifecycleOwner
    // observer opens it on ON_START.
    private val _syncActive = MutableStateFlow(false)
    val syncActive: StateFlow<Boolean> = _syncActive.asStateFlow()

    // elapsedRealtime of the ON_STOP that parked us, null while foregrounded
    // (EXP-656). SystemClock.elapsedRealtime, NOT a coroutine `delay`: the
    // monotonic clock a delay runs on does not advance in deep sleep, which is
    // why the old "park 30s after ON_STOP" timer frequently never fired on a
    // phone that went to sleep right after leaving the app.
    @Volatile private var backgroundedAtMs: Long? = null

    // Debounce gate for unforced kicks: foreground + network-available +
    // several pushes can land within the same second, and 23 shapes each
    // dropping a live connection per trigger is a real cost.
    private val lastKickGate = AtomicLong(0L)

    // registerDefaultNetworkCallback replays the CURRENT network immediately —
    // but ONLY when a default network exists at registration time. Seeded in
    // registerNetworkCallback: false (skip the next onAvailable, it's the
    // replay) when online at registration, true when offline — else an offline
    // cold start would discard the first REAL connectivity-restored callback,
    // the exact transition this callback exists to catch.
    private val sawFirstNetworkCallback = AtomicBoolean(false)
    // Edge detector for onCapabilitiesChanged: that callback fires constantly,
    // and only the not-validated → validated transition is a reason to kick.
    private val lastNetworkValidated = AtomicBoolean(false)
    // Throttles the Logcat line for dropped columns to once per (account, shape,
    // column-set) — the diagnostics Set already dedupes for the UI.
    private val loggedDroppedColumns = java.util.Collections.synchronizedSet(mutableSetOf<String>())

    private fun reportDroppedColumns(accountId: String, shape: String, columns: Set<String>) {
        if (columns.isEmpty()) return
        stats.reportDropped(accountId, shape, columns)
        val key = "$accountId|$shape|${columns.sorted().joinToString(",")}"
        if (loggedDroppedColumns.add(key)) {
            android.util.Log.i("SyncManager", "[$shape] dropped unknown columns: ${columns.sorted()}")
        }
    }

    fun start() {
        // #ERR-54: a process killed mid-poll leaves its spooled response behind.
        val startedAt = System.currentTimeMillis()
        scope.launch(Dispatchers.IO) { runNonFatal { SpooledBody.deleteLeftovers(before = startedAt) } }
        scope.launch {
            // Reconcile on every change to the signed-in-account set. Map to
            // just the set of "signed in" accountIds so unrelated mutations
            // (lastUsedAt touches, name updates) don't churn the pipelines.
            auth.accounts
                .map { list -> list.filter { it.token != null }.map { it.id }.toSet() }
                .distinctUntilChanged()
                .collect { signedIn -> reconcile(signedIn) }
        }
        registerNetworkCallback()
    }

    /**
     * A returning network is the other half of the foreground kick: coming back
     * from a dead radio, the parked loops are sitting on sockets that will only
     * fail when their timeout expires. Kick them the moment connectivity is
     * back instead.
     *
     * `onAvailable` alone is not enough (EXP-304). A network can be "available"
     * from the framework's point of view long before it can carry a request —
     * a VPN establishing its tunnel, private DNS resolving, the radio finishing
     * validation. During that gap every shape burned DNS/connect failures and
     * climbed the backoff ladder, and then NOTHING woke them once the path went
     * usable, because no new network ever appeared. `onCapabilitiesChanged`
     * (gaining NET_CAPABILITY_VALIDATED) and `onLinkPropertiesChanged` (DNS
     * servers showing up) are the callbacks that DO fire for that transition.
     * All three funnel through the same [kick] debounce, so a burst of
     * callbacks still costs one kick.
     */
    private fun registerNetworkCallback() {
        val manager = context.getSystemService(ConnectivityManager::class.java) ?: return
        // Some OEM builds throw TooManyRequestsException here; losing the
        // network kick is survivable, crashing at startup is not.
        runCatching {
            // The registration replay only happens when a default network
            // exists RIGHT NOW; offline, the first onAvailable is already the
            // real offline→online transition and must not be swallowed.
            sawFirstNetworkCallback.set(manager.activeNetwork == null)
            manager.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                // Binder thread — ShapeClient.kick is thread-safe by design.
                override fun onAvailable(network: Network) {
                    if (!sawFirstNetworkCallback.getAndSet(true)) return
                    kick("network-available")
                }

                override fun onCapabilitiesChanged(
                    network: Network,
                    capabilities: NetworkCapabilities,
                ) {
                    // Only the edge INTO validated matters; this fires often
                    // (signal strength, metered-ness) and re-kicking on every
                    // tick would drop 16 healthy long-polls for nothing.
                    val validated =
                        capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
                    if (validated && !lastNetworkValidated.getAndSet(true)) {
                        kick("network-validated")
                    } else if (!validated) {
                        lastNetworkValidated.set(false)
                    }
                }

                override fun onLinkPropertiesChanged(
                    network: Network,
                    linkProperties: LinkProperties,
                ) {
                    // DNS servers appearing (or being swapped by a VPN) is
                    // exactly the "UnresolvedAddressException on 15 of 16
                    // shapes" case; anything else here is harmless noise the
                    // debounce absorbs.
                    if (linkProperties.dnsServers.isNotEmpty()) kick("network-dns")
                }

                override fun onLost(network: Network) {
                    lastNetworkValidated.set(false)
                }
            })
        }.onFailure {
            android.util.Log.w("SyncManager", "network callback not registered: ${it.message}")
        }
    }

    /**
     * The process moved between foreground and background
     * (ProcessLifecycleOwner ON_START / ON_STOP, wired in `ExponentialApp`).
     *
     * EXP-656, matching Electric's own client contract (electric-protocol
     * README §4): background cancels the in-flight long-polls AT ONCE — the
     * grace window is gone, because it was a `delay()` on a clock that stops in
     * deep sleep, so the 20 live polls per account were regularly carried into
     * suspension still "open". ProcessLifecycleOwner already debounces ON_STOP
     * by 700ms, which is all the rotation/config-change cover this needs.
     *
     * Foreground evicts the idle pooled connections when we were away long
     * enough for the radio to have killed them silently
     * ([CONNECTION_STALE_AFTER_BACKGROUND_MS]) and only THEN reopens the gate.
     * Order matters twice over: `evictAll()` closes idle connections only, so
     * the immediate park is its prerequisite, and evicting after the gate
     * opened would pull the socket out from under the catch-up polls it just
     * started. There is deliberately NO kick fan-out here — the gate's
     * false→true edge IS the kick (see [ShapeClient.run]), and a fan-out on top
     * would cancel exactly those polls. The kick stamps are still written so
     * `isCatchingUp` and the steer store's fan-out keep working.
     */
    fun setForeground(foreground: Boolean) {
        if (!foreground) {
            backgroundedAtMs = SystemClock.elapsedRealtime()
            if (_syncActive.value) {
                android.util.Log.i("SyncManager", "parking shape loops (backgrounded)")
            }
            _syncActive.value = false
            return
        }
        val now = SystemClock.elapsedRealtime()
        val backgroundedFor = backgroundedAtMs?.let { now - it }
        backgroundedAtMs = null
        if (shouldDropPooledConnections(backgroundedFor)) {
            // Main thread: closing a socket without SO_LINGER does no blocking
            // I/O, so this is StrictMode-safe. Wrapped anyway — a failed
            // eviction must never keep the app from resuming sync.
            runCatching { connectionPool.evictAll() }
                .onSuccess {
                    android.util.Log.i(
                        "SyncManager",
                        "evicted pooled connections (backgrounded ${backgroundedFor}ms)",
                    )
                }
                .onFailure {
                    android.util.Log.w("SyncManager", "connection eviction failed: ${it.message}")
                }
        }
        lastKickGate.set(now)
        _lastKickAt.value = now
        if (!_syncActive.value) android.util.Log.i("SyncManager", "resuming shape loops")
        _syncActive.value = true
    }

    /**
     * Poll every shape of every account NOW (see [ShapeClient.kick]) —
     * app foreground, a returning network, an arriving push, a pull-to-refresh.
     * Unforced calls are debounced to one per [KICK_DEBOUNCE_MS]; [force]
     * bypasses that for user-initiated refreshes, which must never silently do
     * nothing.
     */
    fun kick(reason: String, force: Boolean = false) {
        val now = SystemClock.elapsedRealtime()
        if (!force) {
            val previous = lastKickGate.get()
            if (now - previous < KICK_DEBOUNCE_MS) return
            if (!lastKickGate.compareAndSet(previous, now)) return
        } else {
            lastKickGate.set(now)
        }
        android.util.Log.i("SyncManager", "kick($reason)")
        _lastKickAt.value = now
        val clients = synchronized(lock) { pipelines.values.flatMap { it.clients } }
        clients.forEach { it.kick() }
    }

    /// Sign out a specific account: cancel its pipeline. The Room cache
    /// outlives the sign-out only for a row that is still the instance's
    /// re-login target: a signed-out DUPLICATE (same instance already has a
    /// signed-in row) is dropped together with its files by the launch prune
    /// (`AccountDeduplicator`). Full deletion on demand:
    /// `DatabaseHolder.deleteFiles(accountId)` from Settings.
    suspend fun signOut(accountId: String) {
        cancelPipeline(accountId)
        stats.clearAccount(accountId)
        health.clearAccount(accountId)
    }

    /// Sign out the ACTIVE account. Used by AppViewModel's active-account
    /// paths (clearInstance / signOut); ServerDetailScreen manages arbitrary
    /// accounts and calls the explicit `signOut(accountId)` overload instead.
    suspend fun signOut() {
        auth.defaultAccountId.value?.let { signOut(it) }
    }

    // MARK: - Reconciliation

    // Keyed to the SET of signed-in accounts, not the active account: rapid
    // account switches don't churn pipelines at all (every signed-in account
    // keeps syncing in the background). UI account scoping is reactive
    // (accountDatabaseFlow), so there is no rebuild race to coordinate with.
    // Sign-out cleanup still works through two redundant paths: signOut()
    // cancels the pipeline directly, and the accounts collector in start()
    // sees the token disappear and reconciles (both are idempotent).
    private fun reconcile(signedIn: Set<String>) {
        synchronized(lock) {
            val running = pipelines.keys.toSet()

            // Cancel pipelines for accounts no longer signed in.
            for (accountId in running - signedIn) {
                pipelines.remove(accountId)?.jobs?.forEach { it.cancel() }
                stats.clearAccount(accountId)
                health.clearAccount(accountId)
                android.util.Log.i("SyncManager", "Cancelled shape pipeline for $accountId")
            }

            // Launch pipelines for newly signed-in accounts.
            for (accountId in signedIn - running) {
                val db = databaseHolder.database(forAccountId = accountId)
                pipelines[accountId] = launchPipeline(accountId, db)
                android.util.Log.i("SyncManager", "Launched shape pipeline (23 shapes) for $accountId")
            }
        }
    }

    /**
     * #FEED-328 (team-leave.json): the viewer LEFT [teamId] on [accountId].
     * (1) Drop the team from the local store in one transaction
     * ([TeamLeave.drops] over this account's synced tables: the `teams` row
     * and every `team_id` row), so it leaves the team list, the sidebar and
     * Needs you before any sync; (2) restart the account's pipeline: every
     * team-scoped shape's where clause rotated with the membership, and a
     * live hold would otherwise serve the old one for up to ~60 s. The
     * fresh polls 400/409 and re-snapshot without the team. (A [kick] is not
     * enough: a shape that just polled ignores it.)
     */
    suspend fun forgetTeam(accountId: String, teamId: String) {
        val db = databaseHolder.database(forAccountId = accountId)
        val tables = synchronized(lock) { pipelines[accountId]?.tables } ?: listOf("teams")
        val sqlite = db.openHelper.writableDatabase
        val drops = TeamLeave.drops(tables.map { TeamLeave.SyncedTable(it, schemaCache.of(sqlite, it).columns) })
        db.withTransaction {
            for (drop in drops) {
                sqlite.execSQL("DELETE FROM \"${drop.table}\" WHERE \"${drop.column}\" = ?", arrayOf(teamId))
            }
        }
        restartPipeline(accountId)
    }

    /** Cancel [accountId]'s shape loops (waiting for them to stop, so no old
     *  batch lands after) and launch fresh ones; the cursors stay. Any
     *  membership change (#EXP-2277: a team created or joined) rotates every
     *  member-only shape's scope. A no-op for an account not syncing. */
    suspend fun restartPipeline(accountId: String) {
        val old = synchronized(lock) { pipelines.remove(accountId) } ?: return
        old.jobs.forEach { it.cancelAndJoin() }
        synchronized(lock) {
            // reconcile() may have relaunched it meanwhile, or signed it out.
            if (accountId in pipelines) return
            if (auth.accounts.value.none { it.id == accountId && it.token != null }) return
            pipelines[accountId] = launchPipeline(accountId, databaseHolder.database(forAccountId = accountId))
            android.util.Log.i("SyncManager", "Restarted shape pipeline for $accountId")
        }
    }

    private suspend fun cancelPipeline(accountId: String) {
        val pipeline = synchronized(lock) { pipelines.remove(accountId) }
        pipeline?.jobs?.forEach { it.cancel() }
    }

    // MARK: - Per-account shape launch

    private fun launchPipeline(accountId: String, db: ExponentialDatabase): Pipeline {
        // Threaded into every shape so each one reports phase/rows/errors to the
        // Sync Diagnostics screen.
        // [optional] = a shape an older server may not serve yet (#FEED-219
        // composer_drafts): its failures stay in the stats and never reach
        // the offline banner, so a 404 there leaves sync healthy.
        fun reporter(shape: String, optional: Boolean = false) = ShapeReporter(
            onPhase = { phase -> stats.setPhase(accountId, shape, phase) },
            onApplied = { n -> stats.addRows(accountId, shape, n) },
            onError = { authFailure, message, schema ->
                stats.incError(accountId, shape, authFailure = authFailure, message = message, schema = schema)
                if (!optional) health.recordFailure(accountId, message ?: "sync poll failed")
            },
            onSuccess = {
                stats.clearError(accountId, shape)
                health.recordSuccess(accountId)
            },
            onPollTiming = { kind, ms, rows ->
                stats.recordPoll(accountId, shape, kind, ms, rows)
                // Only the interesting ones reach Logcat: a live hold returning
                // after 60s of nothing is normal and would just be noise.
                if (kind != "live" || rows > 0) {
                    android.util.Log.i("SyncManager", "[$shape] $kind poll ${ms}ms, $rows rows")
                }
            },
            onDropped = { cols -> reportDroppedColumns(accountId, shape, cols) },
            onDecodeDrop = { stats.reportDecodeDrop(accountId, shape) },
            onRecovering = { stats.setRecovering(accountId, shape) },
            // A rejected bearer (401, never 403) signs THIS account out
            // locally; the token disappearing is what the accounts collector
            // above reconciles into cancelling this pipeline.
            onUnauthorized = { presented -> sessionInvalidator.invalidate(accountId, presented) },
        )

        // Per-account credential providers: read the specific account's URL +
        // token from AuthRepository.accounts at call time, so a future token
        // refresh on one server doesn't disturb any other.
        val baseUrl: () -> String? = {
            auth.accounts.value.firstOrNull { it.id == accountId }?.instanceUrl
        }
        val token: () -> String? = {
            auth.accounts.value.firstOrNull { it.id == accountId }?.token
        }

        val offsetDao = db.electricOffsetDao()
        val teamDao = db.teamDao()
        val boardDao = db.boardDao()
        val issueDao = db.issueDao()
        val labelDao = db.labelDao()
        val issueStatusDao = db.issueStatusDao()
        val issueLabelDao = db.issueLabelDao()
        val issueRelationDao = db.issueRelationDao()
        val userDao = db.userDao()
        val teamMemberDao = db.teamMemberDao()
        val teamInviteDao = db.teamInviteDao()
        val commentDao = db.commentDao()
        val attachmentDao = db.attachmentDao()
        val notificationDao = db.notificationDao()
        val issueSubscriberDao = db.issueSubscriberDao()
        val issueEventDao = db.issueEventDao()
        val deviceDao = db.deviceDao()
        val deviceWorktreeDao = db.deviceWorktreeDao()
        val cloudDeviceDao = db.cloudDeviceDao()
        val sidebarLayoutDao = db.sidebarLayoutDao()
        val repositoryDao = db.repositoryDao()
        val issueDraftDao = db.issueDraftDao()
        val composerDraftDao = db.composerDraftDao()
        val sessionDao = db.sessionDao()
        val sessionIssueDao = db.sessionIssueDao()
        val messageDao = db.messageDao()
        val pullRequestDao = db.pullRequestDao()
        val pullRequestIssueDao = db.pullRequestIssueDao()
        val pullRequestCheckDao = db.pullRequestCheckDao()
        val ciRunDao = db.ciRunDao()
        val ciJobDao = db.ciJobDao()
        val mergeTrainDao = db.mergeTrainDao()
        val mergeTrainEventDao = db.mergeTrainEventDao()
        val sessionReadDao = db.sessionReadDao()
        val agentDefinitionDao = db.agentDefinitionDao()
        val eventDao = db.eventDao()
        val promptDao = db.promptDao()
        val skillDao = db.skillDao()
        val designSystemDao = db.designSystemDao()
        val designSystemVersionDao = db.designSystemVersionDao()
        val designSystemDefaultDao = db.designSystemDefaultDao()
        val appDao = db.appDao()
        val appVersionDao = db.appVersionDao()
        val appRecordDao = db.appRecordDao()

        val shapes = listOf(
            launchShape(
                shape = "teams", path = "/api/shapes/teams", tableName = "teams",
                serializer = TeamEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("teams"),
                onInsert = { teamDao.upsert(it) },
                onDelete = { teamDao.deleteById(it.id) },
                onRefetch = { teamDao.clear() },
            ),
            launchShape(
                shape = "boards", path = "/api/shapes/boards", tableName = "boards",
                serializer = BoardEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("boards"),
                onInsert = { boardDao.upsert(it) },
                onDelete = { boardDao.deleteById(it.id) },
                onRefetch = { boardDao.clear() },
            ),
            launchShape(
                shape = "issues", path = "/api/shapes/issues", tableName = "issues",
                serializer = IssueEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("issues"),
                onInsert = { issueDao.upsert(it) },
                onDelete = { issueDao.deleteById(it.id) },
                onRefetch = { issueDao.clear() },
            ),
            launchShape(
                shape = "labels", path = "/api/shapes/labels", tableName = "labels",
                serializer = LabelEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("labels"),
                onInsert = { labelDao.upsert(it) },
                onDelete = { labelDao.deleteById(it.id) },
                onRefetch = { labelDao.clear() },
            ),
            launchShape(
                shape = "issue_statuses", path = "/api/shapes/issue-statuses", tableName = "issue_statuses",
                serializer = IssueStatusEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("issue_statuses"),
                onInsert = { issueStatusDao.upsert(it) },
                onDelete = { issueStatusDao.deleteById(it.id) },
                onRefetch = { issueStatusDao.clear() },
            ),
            launchShape(
                shape = "issue_labels", path = "/api/shapes/issue-labels", tableName = "issue_labels",
                serializer = IssueLabelEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("issue_labels"),
                onInsert = { issueLabelDao.upsert(it) },
                onDelete = { issueLabelDao.delete(it.issueId, it.labelId) },
                onRefetch = { issueLabelDao.clear() },
            ),
            launchShape(
                shape = "issue_relations", path = "/api/shapes/issue-relations", tableName = "issue_relations",
                serializer = IssueRelationEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("issue_relations"),
                onInsert = { issueRelationDao.upsert(it) },
                onDelete = { issueRelationDao.deleteById(it.id) },
                onRefetch = { issueRelationDao.clear() },
            ),
            launchShape(
                shape = "users", path = "/api/shapes/users", tableName = "users",
                serializer = UserEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("users"),
                onInsert = { userDao.upsert(it) },
                onDelete = { userDao.deleteById(it.id) },
                onRefetch = { userDao.clear() },
            ),
            launchShape(
                shape = "team_members", path = "/api/shapes/team-members", tableName = "team_members",
                serializer = TeamMemberEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("team_members"),
                onInsert = { teamMemberDao.upsert(it) },
                onDelete = { teamMemberDao.deleteById(it.id) },
                onRefetch = { teamMemberDao.clear() },
            ),
            launchShape(
                shape = "team_invites", path = "/api/shapes/team-invites", tableName = "team_invites",
                serializer = TeamInviteEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("team_invites"),
                onInsert = { teamInviteDao.upsert(it) },
                onDelete = { teamInviteDao.deleteById(it.id) },
                onRefetch = { teamInviteDao.clear() },
            ),
            launchShape(
                shape = "comments", path = "/api/shapes/comments", tableName = "comments",
                serializer = CommentEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("comments"),
                onInsert = { commentDao.upsert(it) },
                onDelete = { commentDao.deleteById(it.id) },
                onRefetch = { commentDao.clear() },
            ),
            launchShape(
                shape = "attachments", path = "/api/shapes/attachments", tableName = "attachments",
                serializer = AttachmentEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("attachments"),
                onInsert = { attachmentDao.upsert(it) },
                onDelete = { attachmentDao.deleteById(it.id) },
                onRefetch = { attachmentDao.clear() },
            ),
            launchShape(
                shape = "notifications", path = "/api/shapes/notifications", tableName = "notifications",
                serializer = NotificationEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("notifications"),
                onInsert = { notificationDao.upsert(it) },
                onDelete = { notificationDao.deleteById(it.id) },
                onRefetch = { notificationDao.clear() },
            ),
            launchShape(
                shape = "issue_events", path = "/api/shapes/issue-events", tableName = "issue_events",
                serializer = IssueEventEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("issue_events"),
                onInsert = { issueEventDao.upsert(it) },
                onDelete = { issueEventDao.deleteById(it.id) },
                onRefetch = { issueEventDao.clear() },
            ),
            launchShape(
                shape = "issue_subscribers", path = "/api/shapes/issue-subscribers", tableName = "issue_subscribers",
                serializer = IssueSubscriberEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("issue_subscribers"),
                onInsert = { issueSubscriberDao.upsert(it) },
                onDelete = { issueSubscriberDao.deleteById(it.id) },
                onRefetch = { issueSubscriberDao.clear() },
            ),
            launchShape(
                shape = "devices", path = "/api/shapes/devices", tableName = "devices",
                serializer = DeviceEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("devices"),
                onInsert = { deviceDao.upsert(it) },
                onDelete = { deviceDao.deleteById(it.id) },
                onRefetch = { deviceDao.clear() },
            ),
            launchShape(
                shape = "device_worktrees", path = "/api/shapes/device-worktrees", tableName = "device_worktrees",
                serializer = DeviceWorktreeEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("device_worktrees"),
                onInsert = { deviceWorktreeDao.upsert(it) },
                onDelete = { deviceWorktreeDao.deleteById(it.id) },
                onRefetch = { deviceWorktreeDao.clear() },
            ),
            // #EXP-2363 (cloud-device.json): the member's cloud device (the
            // 36th shape), member-only: the owner's row and a row whose devices
            // row is shared with one of the caller's teams. Optional: an older
            // server without the shape 404s here alone.
            launchShape(
                shape = "cloud_devices", path = "/api/shapes/cloud-devices", tableName = "cloud_devices",
                serializer = CloudDeviceEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("cloud_devices", optional = true),
                onInsert = { cloudDeviceDao.upsert(it) },
                onDelete = { cloudDeviceDao.deleteById(it.id) },
                onRefetch = { cloudDeviceDao.clear() },
            ),
            // #EXP-1832: the member's sidebar layout (folders + order) —
            // static per user; the phone shows it read-only.
            launchShape(
                shape = "sidebar_layout", path = "/api/shapes/sidebar-layout", tableName = "sidebar_layout",
                serializer = SidebarLayoutEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("sidebar_layout"),
                onInsert = { sidebarLayoutDao.upsert(it) },
                onDelete = { sidebarLayoutDao.deleteById(it.id) },
                onRefetch = { sidebarLayoutDao.clear() },
            ),
            // #EXP-2171: the team's repositories (the 34th shape; the Teams
            // tab's repository rows), member-only by team. Optional: an older
            // server without the shape 404s here alone.
            launchShape(
                shape = "repositories", path = "/api/shapes/repositories", tableName = "repositories",
                serializer = RepositoryEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("repositories", optional = true),
                onInsert = { repositoryDao.upsert(it) },
                onDelete = { repositoryDao.deleteById(it.id) },
                onRefetch = { repositoryDao.clear() },
            ),
            // EXP-878: unsent issue drafts — static per user, never
            // team/trash scoped (a row renders once its board resolves).
            launchShape(
                shape = "issue_drafts", path = "/api/shapes/issue-drafts", tableName = "issue_drafts",
                serializer = IssueDraftEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("issue_drafts"),
                onInsert = { issueDraftDao.upsert(it) },
                onDelete = { issueDraftDao.deleteById(it.id) },
                onRefetch = { issueDraftDao.clear() },
            ),
            // #FEED-219: every composer's synced draft — static per user like
            // issue_drafts. Optional: a server without the shape 404s here
            // alone, every other shape keeps syncing and the banner stays off.
            launchShape(
                shape = "composer_drafts", path = "/api/shapes/composer-drafts", tableName = "composer_drafts",
                serializer = ComposerDraftEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("composer_drafts", optional = true),
                onInsert = { composerDraftDao.upsert(it) },
                onDelete = { composerDraftDao.deleteById(it.id) },
                onRefetch = { composerDraftDao.clear() },
            ),
            // EXP-1291: the session tree (chats, agents and their
            // sub-sessions) — `shared OR user_id = me` inside the member teams.
            // #EXP-2744: the ROOTS sync whole; a re-snapshot replaces only them.
            launchShape(
                shape = SessionShapes.ROOTS, path = SessionShapes.ROOTS_PATH, tableName = "sessions",
                serializer = SessionEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter(SessionShapes.ROOTS),
                onInsert = { sessionDao.upsert(it) },
                onDelete = { sessionDao.deleteById(it.id) },
                onRefetch = { db.openHelper.writableDatabase.execSQL(SessionShapes.ROOTS_REFETCH_SQL) },
            ),
            // #EXP-2744: the CHILDREN's changes only (`log=changes_only`); their
            // rows load as subsets (SessionRows: the live ones once the stream
            // holds a cursor, a tree when its chat opens, a row by id). A
            // re-snapshot carries no rows, so it wipes nothing: it reloads.
            launchShape(
                shape = SessionShapes.CHILDREN, path = SessionShapes.CHILDREN_PATH, tableName = "sessions",
                serializer = SessionEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter(SessionShapes.CHILDREN),
                extraParams = SessionShapes.CHILDREN_PARAMS,
                initialOffset = SessionShapes.CHILDREN_START,
                onLaunch = { sessionRows.streamLaunched(accountId) },
                onPolled = { sessionRows.streamPolled(accountId) },
                onInsert = { sessionDao.upsert(it) },
                onDelete = { sessionDao.deleteById(it.id) },
                onRefetch = { sessionRows.streamResnapshot(accountId) },
            ),
            // A chat's issues (on the ROOT), hidden with the issue's board.
            launchShape(
                shape = "session_issues", path = "/api/shapes/session-issues", tableName = "session_issues",
                serializer = SessionIssueEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("session_issues"),
                onInsert = { sessionIssueDao.upsert(it) },
                onDelete = { sessionIssueDao.deleteById(it.id) },
                onRefetch = { sessionIssueDao.clear() },
            ),
            // The Conversation of every visible session.
            launchShape(
                shape = "messages", path = "/api/shapes/messages", tableName = "messages",
                serializer = MessageEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("messages"),
                onInsert = { messageDao.upsert(it) },
                onDelete = { messageDao.deleteById(it.id) },
                onRefetch = { messageDao.clear() },
            ),
            // Every PR of the member teams (all PR + branch state).
            launchShape(
                shape = "pull_requests", path = "/api/shapes/pull-requests", tableName = "pull_requests",
                serializer = PullRequestEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("pull_requests"),
                onInsert = { pullRequestDao.upsert(it) },
                onDelete = { pullRequestDao.deleteById(it.id) },
                onRefetch = { pullRequestDao.clear() },
            ),
            // Which issues a PR closes (team-scoped, board trash/archive).
            launchShape(
                shape = "pull_request_issues", path = "/api/shapes/pull-request-issues", tableName = "pull_request_issues",
                serializer = PullRequestIssueEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("pull_request_issues"),
                onInsert = { pullRequestIssueDao.upsert(it) },
                onDelete = { pullRequestIssueDao.deleteById(it.id) },
                onRefetch = { pullRequestIssueDao.clear() },
            ),
            // #EXP-1611: the CI checks of every PR (team-scoped, member-only).
            launchShape(
                shape = "pull_request_checks", path = "/api/shapes/pull-request-checks", tableName = "pull_request_checks",
                serializer = PullRequestCheckEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("pull_request_checks"),
                onInsert = { pullRequestCheckDao.upsert(it) },
                onDelete = { pullRequestCheckDao.deleteById(it.id) },
                onRefetch = { pullRequestCheckDao.clear() },
            ),
            // #EXP-1617 / #EXP-1804: our own CI's runs and jobs (the run page,
            // the CI page), member-only by team. Optional like
            // composer_drafts: a server without the shapes 404s here alone.
            launchShape(
                shape = "ci_runs", path = "/api/shapes/ci-runs", tableName = "ci_runs",
                serializer = CiRunEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("ci_runs", optional = true),
                onInsert = { ciRunDao.upsert(it) },
                onDelete = { ciRunDao.deleteById(it.id) },
                onRefetch = { ciRunDao.clear() },
            ),
            launchShape(
                shape = "ci_jobs", path = "/api/shapes/ci-jobs", tableName = "ci_jobs",
                serializer = CiJobEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("ci_jobs", optional = true),
                onInsert = { ciJobDao.upsert(it) },
                onDelete = { ciJobDao.deleteById(it.id) },
                onRefetch = { ciJobDao.clear() },
            ),
            // #EXP-2214 (ci-page.json MERGE QUEUE TAB): the merge queue's runs
            // and history, member-only by team. Optional: a server without
            // the shapes 404s here alone.
            launchShape(
                shape = "merge_trains", path = "/api/shapes/merge-trains", tableName = "merge_trains",
                serializer = MergeTrainEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("merge_trains", optional = true),
                onInsert = { mergeTrainDao.upsert(it) },
                onDelete = { mergeTrainDao.deleteById(it.id) },
                onRefetch = { mergeTrainDao.clear() },
            ),
            launchShape(
                shape = "merge_train_events", path = "/api/shapes/merge-train-events", tableName = "merge_train_events",
                serializer = MergeTrainEventEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("merge_train_events", optional = true),
                onInsert = { mergeTrainEventDao.upsert(it) },
                onDelete = { mergeTrainEventDao.deleteById(it.id) },
                onRefetch = { mergeTrainEventDao.clear() },
            ),
            // EXP-1323: the viewer's read marks — static per user.
            launchShape(
                shape = "session_reads", path = "/api/shapes/session-reads", tableName = "session_reads",
                serializer = SessionReadEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("session_reads"),
                onInsert = { sessionReadDao.upsert(it) },
                onDelete = { sessionReadDao.deleteById(it.id) },
                onRefetch = { sessionReadDao.clear() },
            ),
            // NEW-2: the team agents (definitions; instructions server-only).
            launchShape(
                shape = "agents", path = "/api/shapes/agents", tableName = "agents",
                serializer = AgentDefinitionEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("agents"),
                onInsert = { agentDefinitionDao.upsert(it) },
                onDelete = { agentDefinitionDao.deleteById(it.id) },
                onRefetch = { agentDefinitionDao.clear() },
            ),
            // NEW-2: the member teams' events (team-scoped).
            launchShape(
                shape = "events", path = "/api/shapes/events", tableName = "events",
                serializer = EventEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("events"),
                onInsert = { eventDao.upsert(it) },
                onDelete = { eventDao.deleteById(it.id) },
                onRefetch = { eventDao.clear() },
            ),
            // NEW-2: saved prompts (replace actions; body server-only).
            launchShape(
                shape = "prompts", path = "/api/shapes/prompts", tableName = "prompts",
                serializer = PromptEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("prompts"),
                onInsert = { promptDao.upsert(it) },
                onDelete = { promptDao.deleteById(it.id) },
                onRefetch = { promptDao.clear() },
            ),
            // #EXP-1661: the team skills (body server-only, `skills.get`).
            launchShape(
                shape = "skills", path = "/api/shapes/skills", tableName = "skills",
                serializer = SkillEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("skills"),
                onInsert = { skillDao.upsert(it) },
                onDelete = { skillDao.deleteById(it.id) },
                onRefetch = { skillDao.clear() },
            ),
            // #EXP-2329: the team design systems (draft included), their
            // published versions (document-less) and the defaults, member-only
            // by team. Optional: a server without the shapes 404s here alone.
            launchShape(
                shape = "design_systems", path = "/api/shapes/design-systems", tableName = "design_systems",
                serializer = DesignSystemEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("design_systems", optional = true),
                onInsert = { designSystemDao.upsert(it) },
                onDelete = { designSystemDao.deleteById(it.id) },
                onRefetch = { designSystemDao.clear() },
            ),
            launchShape(
                shape = "design_system_versions", path = "/api/shapes/design-system-versions", tableName = "design_system_versions",
                serializer = DesignSystemVersionEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("design_system_versions", optional = true),
                onInsert = { designSystemVersionDao.upsert(it) },
                onDelete = { designSystemVersionDao.deleteById(it.id) },
                onRefetch = { designSystemVersionDao.clear() },
            ),
            launchShape(
                shape = "design_system_defaults", path = "/api/shapes/design-system-defaults", tableName = "design_system_defaults",
                serializer = DesignSystemDefaultEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("design_system_defaults", optional = true),
                onInsert = { designSystemDefaultDao.upsert(it) },
                onDelete = { designSystemDefaultDao.deleteById(it.id) },
                onRefetch = { designSystemDefaultDao.clear() },
            ),
            // #EXP-1730 phase A: no `conversations` shape any more — messages
            // key by `messages.session_id`, the list reads `sessions.digest`.
            // VAPP-110: the team's apps (the head package rides along) and
            // their versions (package-less).
            launchShape(
                shape = "apps", path = "/api/shapes/apps", tableName = "apps",
                serializer = AppEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("apps"),
                onInsert = { appDao.upsert(it) },
                onDelete = { appDao.deleteById(it.id) },
                onRefetch = { appDao.clear() },
            ),
            launchShape(
                shape = "app_versions", path = "/api/shapes/app-versions", tableName = "app_versions",
                serializer = AppVersionEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("app_versions"),
                onInsert = { appVersionDao.upsert(it) },
                onDelete = { appVersionDao.deleteById(it.id) },
                onRefetch = { appVersionDao.clear() },
            ),
            // VAPP-122: the apps' RECORDS (their own data; trash stays behind
            // the shape's static predicates).
            launchShape(
                shape = "app_records", path = "/api/shapes/app-records", tableName = "app_records",
                serializer = AppRecordEntity.serializer(),
                offsetDao = offsetDao, db = db, baseUrl = baseUrl, token = token,
                reporter = reporter("app-records"),
                onInsert = { appRecordDao.upsert(it) },
                onDelete = { appRecordDao.deleteById(it.id) },
                onRefetch = { appRecordDao.clear() },
            ),
        )
        return Pipeline(jobs = shapes.map { it.first }, clients = shapes.map { it.second }, tables = shapes.map { it.third })
    }

    private fun <T : Any> launchShape(
        shape: String,
        path: String,
        tableName: String,
        serializer: KSerializer<T>,
        offsetDao: com.exponential.app.data.db.ElectricOffsetDao,
        db: ExponentialDatabase,
        baseUrl: () -> String?,
        token: () -> String?,
        reporter: ShapeReporter = ShapeReporter(),
        extraParams: Map<String, String> = emptyMap(),
        initialOffset: String = INITIAL_OFFSET,
        onLaunch: () -> Unit = {},
        onPolled: () -> Unit = {},
        onInsert: suspend (T) -> Unit,
        onDelete: suspend (T) -> Unit,
        onRefetch: suspend () -> Unit,
    ): Triple<Job, ShapeClient<*>, String> {
        val shapeClient = ShapeClient(
            client = client,
            baseUrlProvider = baseUrl,
            tokenProvider = token,
            shapeName = shape,
            urlPath = path,
            valueSerializer = serializer,
            offsetDao = offsetDao,
            json = json,
            onPhase = reporter.onPhase,
            onApplied = reporter.onApplied,
            onError = reporter.onError,
            onSuccess = {
                reporter.onSuccess()
                onPolled()
            },
            onPollTiming = reporter.onPollTiming,
            onDecodeDrop = { reporter.onDecodeDrop() },
            onRecovering = reporter.onRecovering,
            onUnauthorized = reporter.onUnauthorized,
            // Auto-recovery: mark the shape for a refetch so the next poll
            // pulls a fresh snapshot (the same marker the 409/400 path writes).
            // The rows stay until that snapshot's batch replaces them in one
            // transaction — a local schema drift must not blank the UI first.
            onReset = {
                val saved = offsetDao.get(shape)
                offsetDao.upsert(
                    com.exponential.app.data.db.ElectricOffsetEntity(
                        shape = shape,
                        handle = saved?.handle ?: "",
                        offset = INITIAL_OFFSET,
                        isLive = false,
                        needsRefetch = true,
                    )
                )
            },
            // Every loop of every account rides the one app-lifecycle gate.
            active = syncActive,
            extraParams = extraParams,
            initialOffset = initialOffset,
            // #ERR-54: a whole response (all its onMessages batches) is one
            // transaction; the nested withTransaction below joins it.
            inTransaction = { block -> db.withTransaction { block() } },
            onMessages = { messages ->
                // Apply each long-poll batch in one transaction (parity with iOS
                // applyBatch) so a batch is an atomic write and the concurrent
                // shape loops don't interleave partial writes. Covers both the
                // DAO calls and applyPartialUpdate's raw execSQL (same connection).
                db.withTransaction {
                    for (message in messages) {
                        when (message) {
                            is ShapeMessage.Insert -> onInsert(message.value)
                            // EXP-985: every update is column-wise (see
                            // ShapeMessage.PartialUpdate).
                            is ShapeMessage.PartialUpdate ->
                                applyPartialUpdate(db, tableName, message.key, message.columns, reporter.onDropped)
                            // Electric delete/move-out messages carry PK-only (or
                            // partial) payloads, so the full-entity decode usually
                            // fails and `value` is null. Fall back to deleting by
                            // the PK parsed from the Electric key (iOS parity) —
                            // without this every delete was silently dropped.
                            is ShapeMessage.Delete -> message.value?.let { onDelete(it) }
                                ?: deleteByKey(db, tableName, message.key)
                            ShapeMessage.MustRefetch -> onRefetch()
                            ShapeMessage.UpToDate -> Unit
                        }
                    }
                }
            },
        )
        onLaunch()
        return scope.launch {
            // One-time local repairs (ShapeRepairs.kt; the list is empty
            // until the next one) mark the shape for an atomic refetch BEFORE
            // its first poll. Best-effort: a failed marker write retries on
            // the next launch and must never stop the sync.
            runNonFatal { applyShapeRepairs(offsetDao, shape) }
                .onFailure { if (it is kotlinx.coroutines.CancellationException) throw it }
            shapeClient.run()
        }.let { Triple(it, shapeClient, tableName) }
    }
}

// One unforced kick per second at most: app-foreground, network-available and a
// burst of pushes routinely coincide, and each kick drops 16 live long-polls.
private const val KICK_DEBOUNCE_MS = 1_000L

// How long backgrounded before the pooled connections count as suspect
// (EXP-656). A share-sheet hop, the photo picker or a rotation comes back on
// the SAME warm connection and must not pay for 20 fresh handshakes; anything
// longer and the radio may well have dropped the sockets without telling
// OkHttp, which does not health-check a pooled connection before reusing it.
internal const val CONNECTION_STALE_AFTER_BACKGROUND_MS = 5_000L

/**
 * Whether coming back to the foreground should evict the idle pooled
 * connections first (EXP-656). [backgroundedForMs] is null when the process
 * never parked (a cold launch's first ON_START), which has no stale pool to
 * drop. Pure so the policy is unit-testable without a lifecycle.
 */
internal fun shouldDropPooledConnections(backgroundedForMs: Long?): Boolean =
    backgroundedForMs != null && backgroundedForMs >= CONNECTION_STALE_AFTER_BACKGROUND_MS

/** Per-shape diagnostics callbacks passed from [SyncManager] into [ShapeClient]. */
private class ShapeReporter(
    val onPhase: (String) -> Unit = {},
    val onApplied: (Int) -> Unit = {},
    // (authFailure, message, schemaError): authFailure is HTTP 401/403; schema
    // is true for "no such column/table" and constraint-violation class SQLite
    // failures.
    val onError: (Boolean, String?, Boolean) -> Unit = { _, _, _ -> },
    val onSuccess: () -> Unit = {},
    // (kind, wall-clock ms, rows) for a completed poll — EXP-304 timing.
    val onPollTiming: (String, Long, Int) -> Unit = { _, _, _ -> },
    // Wire columns a partial-update dropped because the local schema predates them.
    val onDropped: (Set<String>) -> Unit = {},
    // A full-row insert was dropped because it failed to decode.
    val onDecodeDrop: () -> Unit = {},
    // An auto-reset of this shape has begun.
    val onRecovering: () -> Unit = {},
    // The server rejected this account's bearer token (HTTP 401 only).
    val onUnauthorized: (presentedToken: String) -> Unit = {},
)

// One schema cache for the whole process: every account's Room instance shares
// the same table definitions, so the PRAGMA read is done once per table.
private val schemaCache = SchemaCache()

private fun parseIdFromKey(key: String): String? {
    val last = key.split("/").lastOrNull() ?: return null
    return last.trim('"')
}

/**
 * Delete a row by its Electric key when the `delete` message carries no
 * decodable value (mirrors iOS `deleteByKey`). Resolves the table's PK columns
 * via [SchemaCache] so composite-PK tables (issue_labels) work too; pure
 * planning lives in [planDeleteByKey]. Runs on the same connection as the
 * batch transaction (like [applyPartialUpdate]).
 */
private fun deleteByKey(db: ExponentialDatabase, table: String, key: String) {
    val schema = schemaCache.of(db.openHelper.writableDatabase, table)
    val plan = planDeleteByKey(schema.pkColumns, key) ?: return
    db.openHelper.writableDatabase.execSQL(
        "DELETE FROM \"$table\" WHERE ${plan.whereClause}",
        plan.args.toTypedArray(),
    )
}

/**
 * Tolerant partial-apply: filter the wire columns to what the local schema
 * actually has (via [SchemaCache]) and skip composite-PK tables entirely, so a
 * server column the client predates (or a join table keyed on something other
 * than `id`) can never abort the batch transaction and freeze the offset. Pure
 * planning lives in [planPartialUpdate]; this method only does I/O + reporting.
 */
private fun applyPartialUpdate(
    db: ExponentialDatabase,
    table: String,
    key: String,
    columnsJson: String,
    onDropped: (Set<String>) -> Unit,
) {
    val id = parseIdFromKey(key) ?: return
    val columns = try {
        kotlinx.serialization.json.Json.parseToJsonElement(columnsJson).jsonObject
    } catch (_: Exception) { return }

    val schema = schemaCache.of(db.openHelper.writableDatabase, table)
    val plan = planPartialUpdate(schema.pkColumns, schema.columns, columns, schema.integerColumns) ?: return
    if (plan.droppedColumns.isNotEmpty()) onDropped(plan.droppedColumns)
    // Pure-unknown partial: no known columns to write, but returning cleanly
    // lets the offset advance instead of refailing the batch forever.
    if (plan.setClause.isEmpty()) return

    db.openHelper.writableDatabase.execSQL(
        "UPDATE \"$table\" SET ${plan.setClause} WHERE \"id\" = ?",
        (plan.args + id).toTypedArray(),
    )
}

/**
 * Lazily-read, per-app-run cache of each table's primary-key columns + full
 * column set + INTEGER-affinity columns, from `PRAGMA table_info`. Shared
 * across account DBs — every account's Room instance has the identical schema.
 */
internal class SchemaCache {
    data class TableSchema(
        val pkColumns: List<String>,
        val columns: Set<String>,
        val integerColumns: Set<String>,
    )

    private val lock = Any()
    private val byTable = mutableMapOf<String, TableSchema>()

    fun of(db: SupportSQLiteDatabase, table: String): TableSchema = synchronized(lock) {
        byTable.getOrPut(table) { read(db, table) }
    }

    private fun read(db: SupportSQLiteDatabase, table: String): TableSchema {
        val columns = linkedSetOf<String>()
        val integerColumns = linkedSetOf<String>()
        val pk = mutableListOf<Pair<Int, String>>()
        db.query("PRAGMA table_info(\"$table\")").use { cursor ->
            val nameIdx = cursor.getColumnIndex("name")
            val typeIdx = cursor.getColumnIndex("type")
            val pkIdx = cursor.getColumnIndex("pk")
            while (cursor.moveToNext()) {
                val name = cursor.getString(nameIdx)
                columns.add(name)
                // SQLite affinity rule 1: any declared type containing "INT" is
                // INTEGER affinity — covers Room's Boolean columns (EXP-185).
                if (cursor.getString(typeIdx).uppercase().contains("INT")) integerColumns.add(name)
                val order = cursor.getInt(pkIdx)
                if (order > 0) pk.add(order to name)
            }
        }
        return TableSchema(
            pkColumns = pk.sortedBy { it.first }.map { it.second },
            columns = columns,
            integerColumns = integerColumns,
        )
    }
}
