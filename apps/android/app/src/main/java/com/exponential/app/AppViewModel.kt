package com.exponential.app

import com.exponential.app.domain.FeedbackStates
import com.exponential.app.domain.IssueDraftPage
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.ShareTargets
import com.exponential.app.domain.SidebarTree
import com.exponential.app.ui.components.Blocking
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.ShellState
import com.exponential.app.data.scope.ScopeSource
import com.exponential.app.data.scope.ScopeStore
import com.exponential.app.data.scope.ScopeSurface
import com.exponential.app.domain.ScopePicker
import com.exponential.app.navigation.AssistantRef
import com.exponential.app.ui.inbox.inboxUnread
import com.exponential.app.ui.settings.AssistantSettingsRouteViewModel
import com.exponential.app.data.api.AuthApi
import com.exponential.app.data.api.UpdateGate
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.ServerAccount
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.electric.SyncHealth
import com.exponential.app.data.electric.SyncHealthTracker
import com.exponential.app.data.electric.SyncManager
import com.exponential.app.data.enet.EnetNodeManager
import com.exponential.app.data.push.PushTokenManager
import com.exponential.app.data.steer.SteerConnectionStore
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOn

data class AppState(
    val instanceUrl: String? = null,
    val token: String? = null,
    val defaultAccountId: String? = null,
    val accounts: List<ServerAccount> = emptyList(),
    // Non-null once the ACTIVE account's server has answered HTTP 426 (this
    // build is below that server's configured minimum, EXP-104) — drives the
    // blocking "Update required" gate. Keyed per instance (REV2-18): a
    // background account's 426 never blocks the app, it only stops that
    // account's sync and raises [gatedOtherServers].
    val updateRequired: UpdateGate.UpgradeInfo? = null,
)

/**
 * [AppState] over the stores, right from its FIRST value (#ERR-63): starting
 * empty told every new activity "signed out" for a moment, so it drew the
 * signed-out screens on a nav controller of their own before the real ones.
 */
internal fun appStateIn(
    scope: CoroutineScope,
    instanceUrl: StateFlow<String?>,
    token: StateFlow<String?>,
    defaultAccountId: StateFlow<String?>,
    accounts: StateFlow<List<ServerAccount>>,
    gated: StateFlow<Map<String, UpdateGate.UpgradeInfo>>,
): StateFlow<AppState> {
    fun of(url: String?, token: String?, id: String?, accounts: List<ServerAccount>, gated: Map<String, UpdateGate.UpgradeInfo>) =
        AppState(
            instanceUrl = url,
            token = token,
            defaultAccountId = id,
            accounts = accounts,
            updateRequired = url?.let { UpdateGate.originKey(it) }?.let { gated[it] },
        )
    return combine(instanceUrl, token, defaultAccountId, accounts, gated) { u, t, id, all, g -> of(u, t, id, all, g) }
        .flowOn(Dispatchers.Default)
        .stateIn(
            scope,
            SharingStarted.Eagerly,
            of(instanceUrl.value, token.value, defaultAccountId.value, accounts.value, gated.value),
        )
}

@HiltViewModel
class AppViewModel @Inject constructor(
    private val auth: AuthRepository,
    private val syncManager: SyncManager,
    private val pushTokenManager: PushTokenManager,
    private val enetNodeManager: EnetNodeManager,
    private val databaseHolder: DatabaseHolder,
    private val shell: ShellState,
    private val scopes: ScopeStore,
    private val updateGate: UpdateGate,
    private val authApi: AuthApi,
    private val steerConnectionStore: SteerConnectionStore,
    private val syncHealthTracker: SyncHealthTracker,
    private val composerDrafts: com.exponential.app.data.composer.ComposerDrafts,
    private val chatStores: com.exponential.app.data.chatstore.ChatStoreManager
) : ViewModel() {

    init {
        // REV2-18: a server that 426s rejects every request from this build, so
        // keep its 16 shape loops from polling forever — for the active account
        // (whose screen is the blocking gate) and, crucially, for background
        // accounts, which used to keep re-triggering the process-global latch.
        viewModelScope.launch {
            combine(updateGate.gated, auth.accounts) { gated, accounts ->
                accounts.filter { it.token != null && it.isGated(gated) }.map { it.id }
            }.collectLatest { ids ->
                if (ids.isEmpty()) return@collectLatest
                // Re-assert on a backing-off schedule rather than stopping once:
                // SyncManager's reconcile consumes the SAME auth.accounts
                // emission on its own dispatcher, so on an account-set change a
                // stop issued here can land BEFORE the relaunch it is meant to
                // undo — and nothing re-emits afterwards to fix it up (the latch
                // is first-wins, so later 426s yield an equal map the StateFlow
                // dedupes), leaving that account's 16 loops polling a server
                // that answers nothing but 426. Cancelling an already-cancelled
                // pipeline is a map lookup against an equal stats map, so the
                // steady-state cost is a no-op tick a minute, and collectLatest
                // drops the whole schedule the moment a newer gated/accounts
                // emission supersedes it.
                var backoffMs = GATED_STOP_REASSERT_MIN_MS
                while (true) {
                    ids.forEach { syncManager.signOut(it) }
                    delay(backoffMs)
                    backoffMs = (backoffMs * 2).coerceAtMost(GATED_STOP_REASSERT_MAX_MS)
                }
            }
        }
    }

    val state: StateFlow<AppState> = appStateIn(
        viewModelScope,
        instanceUrl = auth.instanceUrl,
        token = auth.token,
        defaultAccountId = auth.defaultAccountId,
        accounts = auth.accounts,
        gated = updateGate.gated,
    )

    // Signed-in servers OTHER than the active one that answered 426 (REV2-18).
    // Their pipelines are stopped below; this is the banner that says so, since
    // silently frozen background sync reads as a broken app.
    val gatedOtherServers: StateFlow<List<String>> = combine(
        updateGate.gated,
        auth.accounts,
        auth.defaultAccountId,
    ) { gated, accounts, activeId ->
        accounts
            .filter { it.id != activeId && it.token != null && it.isGated(gated) }
            .map { it.displayName }
            .distinct()
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.Eagerly, emptyList())

    // EXP-533: is the ACTIVE account's sync reaching its server? Drives the
    // floating offline banner. WhileSubscribed, because the model re-evaluates
    // on a 2s timer while a failure streak is open and nothing off-screen
    // needs that.
    val syncHealth: StateFlow<SyncHealth> =
        syncHealthTracker.activeHealth(auth.defaultAccountId)
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), SyncHealth.Ok)

    // #EXP-2555 (`fixtures/sync-indicator.json`): the offline banner's Retry
    // says `Retrying…` for at most 15 s after a kick, offline only. Its
    // 1 s ticker runs only while the banner collects it.
    val retryLabel: StateFlow<String> = combine(
        syncHealthTracker.activeHealth(auth.defaultAccountId),
        syncManager.lastKickAt,
        com.exponential.app.data.electric.elapsedTicker(),
    ) { health, kick, now ->
        com.exponential.app.data.electric.syncIndicator(
            offline = health == SyncHealth.Offline,
            inFlight = kick > 0L,
            sinceMs = kick.takeIf { it > 0L }?.let { now - it },
        ).retryLabel
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(0), com.exponential.app.data.electric.SYNC_RETRY_LABEL)

    // #EXP-2782: unread notifications of every team on EVERY signed-in
    // server (no active account): the inbox circle's count, exactly the
    // inbox page's rows.
    @OptIn(ExperimentalCoroutinesApi::class)
    val unreadCount: StateFlow<Int> = auth.accounts
        .map { accounts -> accounts.filter { it.token != null && it.userId != null }.map { it.id to it.userId!! } }
        .distinctUntilChanged()
        .flatMapLatest { signedIn ->
            if (signedIn.isEmpty()) {
                flowOf(0)
            } else {
                combine(
                    signedIn.map { (accountId, userId) ->
                        val db = databaseHolder.database(forAccountId = accountId)
                        combine(db.notificationDao().observeByUser(userId), db.issueDao().observeAllBrief()) { notifications, issues ->
                            inboxUnread(notifications, issues)
                        }.catch { e -> if (com.exponential.app.data.db.isClosedDatabase(db, e)) emit(0) else throw e }
                    },
                ) { counts -> counts.sum() }
            }
        }.distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.Eagerly, 0)

    // The board the My issues widget opens: the last-used one, else the first
    // board of the first team; null = no board to file on (New issue is off).
    @OptIn(ExperimentalCoroutinesApi::class)
    val newIssueBoardId: StateFlow<String?> = combine(
        accountDatabaseFlow(auth.defaultAccountId, databaseHolder),
        auth.defaultAccountId,
        shell.lastBoardVersion,
    ) { db, accountId, _ -> db to accountId }
        .flatMapLatest { (db, accountId) ->
            if (db == null || accountId == null) flowOf(null)
            else combine(db.boardDao().observeAll(), db.teamDao().observeAll()) { boards, teams ->
                val last = shell.lastBoard(accountId)
                boards.firstOrNull { it.id == last }?.id ?: IssueDraftPage.boards(
                    teams.map { SidebarTree.Team(it.id, it.name) },
                    boards.map { IssueDraftPage.Board(it.id, it.teamId, it.sortOrder) },
                ).boards.firstOrNull()?.id
            }
        }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.Eagerly, null)

    /** #EXP-2249 (scope-picker.json, surface `issue`): the team › board New
     *  issue opens on off a board; no default = the page asks for one. */
    @OptIn(ExperimentalCoroutinesApi::class)
    val newIssueScope: StateFlow<ScopePicker.Default> = combine(
        accountDatabaseFlow(auth.defaultAccountId, databaseHolder),
        auth.defaultAccountId,
        auth.userId,
        scopes.version,
        shell.lastBoardVersion,
    ) { db, accountId, me, _, _ -> Triple(db, accountId, me) }
        .flatMapLatest { (db, accountId, me) ->
            if (db == null || accountId == null) flowOf(ScopePicker.Default())
            else ScopeSource.flow(db).mapLatest {
                scopes.resolve(db, accountId, me, ScopePicker.Mode.TEAM_BOARD, ScopeSurface.Issue)
            }
        }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.Eagerly, ScopePicker.Default())

    // #EXP-2109: the Assistant tab: the viewer's Assistant + their chat with it.
    // #EXP-2782 (no active account): every signed-in server's, the default
    // first; the tab takes the first server that has one ([AssistantRef.pick]).
    @OptIn(ExperimentalCoroutinesApi::class)
    private val assistantFlow = combine(auth.accounts, auth.defaultAccountId) { accounts, default ->
        accounts.filter { it.token != null && it.userId != null }
            .sortedBy { if (it.id == default) 0 else 1 }
            .map { it.id to it.userId!! }
    }
        .distinctUntilChanged()
        .flatMapLatest { servers ->
            if (servers.isEmpty()) flowOf(null)
            else combine(servers.map { (account, me) -> assistantOn(account, me) }) { refs -> AssistantRef.pick(refs.toList()) }
        }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default)

    /** [account]'s Assistant for the viewer [me] there (null = none yet). */
    @OptIn(ExperimentalCoroutinesApi::class)
    private fun assistantOn(account: String, me: String): kotlinx.coroutines.flow.Flow<AssistantRef?> =
        accountDatabaseFlow(flowOf(account), databaseHolder).flatMapLatest { db ->
            if (db == null) flowOf(null)
            else combine(
                db.agentDefinitionDao().observeAll(),
                db.teamDao().observeAll(),
                db.sessionDao().observeAgentsNoDigest(),
            ) { agents, teams, sessions ->
                val id = AssistantSettingsRouteViewModel.assistantOf(agents, teams.map { it.id }, me)
                    ?: return@combine null
                AssistantRef(id, SessionTree.agentChat(id, null, sessions.map(SessionTree::session), me)?.id, account)
            }.catch { e ->
                // A database closing under the read (a sign-out) reads as none.
                if (com.exponential.app.data.db.isClosedDatabase(db, e)) emit(null) else throw e
            }
        }

    val assistant: StateFlow<AssistantRef?> = assistantFlow.stateIn(viewModelScope, SharingStarted.Eagerly, null)

    /** The Assistant as the local rows name it NOW (a cold start's deep link). */
    suspend fun assistantNow(): AssistantRef? = assistant.value ?: assistantFlow.first()

    fun setInstanceUrl(url: String) {
        viewModelScope.launch { auth.setInstanceUrl(url) }
    }

    fun clearInstance() {
        viewModelScope.launch {
            // Capture credentials BEFORE clearInstanceUrl drops the row.
            val active = defaultAccount()
            val accountId = auth.defaultAccountId.value
            // Awaited before the credentials drop — the unregister request
            // needs the bearer token that clearInstanceUrl removes.
            accountId?.let {
                pushTokenManager.unregisterToken(it)
                enetNodeManager.signOut(it, revoke = true)
            }
            // Revoke the server session AFTER the unregister (which needs it
            // live) and BEFORE the token drops locally (REV2-15).
            revokeSession(active)
            syncManager.signOut()
            steerConnectionStore.closeAll()
            // #EDE-114 (chat-store.json SIGN-OUT): a deliberate sign-out deletes
            // the account's chat store (and its old steer tails).
            accountId?.let { chatStores.signOut(it); composerDrafts.signOut(it) }
            auth.clearInstanceUrl()
        }
    }

    fun signOut() {
        viewModelScope.launch {
            // EXP-1275 (D8.5): signing out runs behind the blocking overlay.
            Blocking.whileBlocking(FeedbackStates.BLOCKING_SIGN_OUT) {
                val active = defaultAccount()
                val accountId = auth.defaultAccountId.value
                accountId?.let {
                    pushTokenManager.unregisterToken(it)
                    enetNodeManager.signOut(it, revoke = true)
                }
                revokeSession(active)
                syncManager.signOut()
                steerConnectionStore.closeAll()
                // #EDE-114 (chat-store.json SIGN-OUT): a deliberate sign-out deletes
                // the account's chat store (and its old steer tails).
                accountId?.let { chatStores.signOut(it); composerDrafts.signOut(it) }
                auth.clearToken()
            }
        }
    }

    /**
     * The offline banner's Retry: poll every shape of every account NOW.
     * Forced, so the kick debounce can never make a user-initiated retry
     * silently do nothing.
     */
    fun retrySync() {
        syncManager.kick("offline-banner", force = true)
    }

    /**
     * EXP-1635: where a sharing shortcut's id leads for THIS viewer, null when
     * `parseDirectShareId` rejects it or the agent or chat is no longer theirs
     * to see (share-targets.json: step 1 takes over).
     */
    suspend fun resolveDirectShare(id: String): com.exponential.app.data.ChatShareRoute? {
        val target = ShareTargets.parseDirectShareId(id) ?: return null
        // #EXP-2782 (no active account): the shortcuts list every signed-in
        // server's agents and chats; the id opens on the server holding it.
        val account = when (target.kind) {
            ShareTargets.Kind.Agent -> com.exponential.app.data.db.agentAccount(auth, databaseHolder, target.id)
            ShareTargets.Kind.Chat -> com.exponential.app.data.db.sessionAccount(auth, databaseHolder, target.id)
        } ?: return null
        val db = databaseHolder.database(forAccountId = account)
        val me = auth.accounts.value.firstOrNull { it.id == account }?.userId
        return when (target.kind) {
            ShareTargets.Kind.Agent -> {
                val row = db.agentDefinitionDao().observeById(target.id).first() ?: return null
                val visible = SessionTree.listAgents(
                    listOf(SessionTree.agentDefinition(row)),
                    emptyList(),
                    row.teamId,
                    me,
                )
                if (visible.isEmpty()) null else com.exponential.app.data.ChatShareRoute(row.teamId, pick = row.id, accountId = account)
            }
            ShareTargets.Kind.Chat -> {
                val row = db.sessionDao().observeById(target.id).first() ?: return null
                com.exponential.app.data.ChatShareRoute(row.teamId, sessionId = row.id, accountId = account)
            }
        }
    }

    fun removeAccount(id: String) {
        viewModelScope.launch { removeAccountAwaiting(id) }
    }

    // The body of [removeAccount], as a suspend function: callers that must
    // sequence work AFTER the removal has fully settled (signOutOfGatedServer)
    // have to await it instead of racing the coroutine removeAccount() fires
    // and forgets.
    private suspend fun removeAccountAwaiting(id: String) {
        val account = auth.accounts.value.firstOrNull { it.id == id }
        pushTokenManager.unregisterToken(id)
        enetNodeManager.signOut(id, revoke = true)
        revokeSession(account)
        steerConnectionStore.closeAll()
        chatStores.signOut(id)
        composerDrafts.signOut(id)
        auth.removeAccount(id)
        databaseHolder.deleteFiles(id)
    }

    // The blocking 426 gate's escape hatch (REV2-18): remove the offending
    // account outright. Clearing just its token would leave that server's
    // account signed out but still present, so the gate would re-latch off its
    // own login round-trips instead of falling through to another signed-in
    // server (AccountStore.remove re-activates the most recent one) or the
    // instance picker.
    fun signOutOfGatedServer() {
        val account = defaultAccount() ?: return
        viewModelScope.launch {
            // AWAIT the removal before clearing the latch. The removal's own
            // push unregister is a tRPC call to the very server that is 426ing,
            // and that response re-latches the origin through
            // HttpClientProvider's validator — a clear() issued before it lands
            // is silently undone, and the stale latch then blocks re-adding the
            // server for the rest of the app run (exactly what clear() exists
            // to prevent).
            removeAccountAwaiting(account.id)
            // Keep the latch while another account still lives on that server —
            // the same 426 gates it too.
            val origin = UpdateGate.originKey(account.instanceUrl)
            val othersOnServer = auth.accounts.value.any {
                it.id != account.id && UpdateGate.originKey(it.instanceUrl) == origin
            }
            if (!othersOnServer) updateGate.clear(account.instanceUrl)
        }
    }

    private fun defaultAccount(): ServerAccount? =
        auth.defaultAccountId.value?.let { id -> auth.accounts.value.firstOrNull { it.id == id } }

    // Best-effort server-side session revocation — sign-out must actually end
    // the Better Auth session, not just drop the local token copy (REV2-15).
    private suspend fun revokeSession(account: ServerAccount?) {
        val token = account?.token ?: return
        authApi.signOut(account.instanceUrl, token)
    }

}

// Re-assert cadence for the gated-account pipeline stop (REV2-18). Starts fast
// enough that the reconcile-relaunch race closes within a blink of the account
// change that opened it, then backs off to a once-a-minute insurance tick for
// as long as a signed-in server stays gated.
private const val GATED_STOP_REASSERT_MIN_MS = 200L
private const val GATED_STOP_REASSERT_MAX_MS = 60_000L

// Does this account's server sit behind a 426 update gate? Matching is by
// instance origin, the same key HttpClientProvider latches responses under.
private fun ServerAccount.isGated(gated: Map<String, UpdateGate.UpgradeInfo>): Boolean {
    val key = UpdateGate.originKey(instanceUrl) ?: return false
    return gated.containsKey(key)
}
