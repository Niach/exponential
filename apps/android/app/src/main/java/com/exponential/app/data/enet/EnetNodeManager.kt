package com.exponential.app.data.enet

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.util.Log
import com.exponential.app.data.api.CreateSessionKeyInput
import com.exponential.app.data.api.InstallsApi
import com.exponential.app.data.api.RegisterInstallInput
import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.api.PendingWrap
import com.exponential.app.data.api.ResignWrap
import com.exponential.app.data.api.TeamInstall
import com.exponential.app.data.api.SessionKeysApi
import com.exponential.app.data.db.MultiAccountTeamRepository
import com.exponential.app.data.sealed.RootSight
import com.exponential.app.data.sealed.sightOfRoot
import com.exponential.app.data.sealed.EnetTrustCrypto
import com.exponential.app.data.sealed.HolderApi
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.sealed.InstallTrustKeeper
import com.exponential.app.data.sealed.SealedFfi
import com.exponential.app.data.sealed.SealedKeys
import com.exponential.app.data.sealed.TreeKeyHolder
import com.exponential.app.data.sealed.TreeKeyStore
import com.exponential.app.data.sealed.WrapSignerFfi
import com.exponential.app.data.sealed.WrapTarget
import dagger.hilt.android.qualifiers.ApplicationContext
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull

/**
 * EXP-1457 step 1 / VAPP-40: every signed-in account runs one eNet node on
 * this install, registered with the install registry, admitting only the
 * installs of its teams.
 *
 * - Lazy and off the main thread: [start] only launches coroutines on
 *   Dispatchers.IO; JNA and the eNet `.so` load on the first facade call there.
 * - A node starts (and `installs.register`s) when its account signs in or at
 *   app start; its allowlist reloads then, on every team change and every
 *   [REFRESH_MS].
 * - The account's credentials dropping (sign-out, a dead session) stops its
 *   node; an explicit sign-out of this install also revokes it ([signOut]).
 * - EXP-1459: a registered install is a tree-key HOLDER ([TreeKeyHolder]):
 *   on start, every [HOLDER_MS] and whenever a screen met a key it lacks.
 *   An account's stored tree keys open content from app start, offline too.
 */
@Singleton
class EnetNodeManager @Inject constructor(
    @ApplicationContext private val context: Context,
    private val auth: AuthRepository,
    private val teams: MultiAccountTeamRepository,
    private val api: InstallsApi,
    private val identities: EnetIdentityStore,
    private val treeKeys: TreeKeyStore,
    private val sessionKeys: SessionKeysApi,
    private val dbs: DatabaseHolder,
    private val phoneRunner: com.exponential.app.data.phonerunner.PhoneRunnerSettings,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val lock = Mutex()
    private val wake = Channel<Unit>(Channel.CONFLATED)
    private val nodes = ConcurrentHashMap<String, InstallNode>()
    private val holders = ConcurrentHashMap<String, TreeKeyHolder>()
    private val installIds = ConcurrentHashMap<String, String>()

    // #EXP-2161: per account, what its synced rows say of each root (one not here = unknown).
    private val rootSights = ConcurrentHashMap<String, Map<String, RootSight>>()

    /**
     * #EXP-1950 (install-trust.json): the pin store and the four rules of
     * every signed-in account on this install (record-only, release 1). The
     * holders follow `installs.trust` through it; the approval rows and the
     * waiting state read its [InstallTrustKeeper.snapshots].
     */
    val trust = InstallTrustKeeper(
        api = api,
        crypto = EnetTrustCrypto,
        persistence = treeKeys.trust,
        identity = { accountId -> identities.vault.identity(accountId, create = false) },
        see = { accountId, rootId -> rootSights[accountId]?.get(rootId) ?: RootSight.Unknown },
    )

    // #EDE-114: the registry lists each account's node last loaded, per team
    // (the chat store's catch-up holders and its page access rule).
    private val registries = ConcurrentHashMap<String, Map<String, List<TeamInstall>>>()
    private val holderWake = Channel<Unit>(Channel.CONFLATED)

    // EXP-1524: the accounts whose node is registered AND has loaded its
    // allowlist. Before that a node can neither reach a teammate's device
    // (no relay address, EXP-1471) nor hear its replies (allowlist empty).
    private val _ready = MutableStateFlow<Set<String>>(emptySet())
    val ready: StateFlow<Set<String>> = _ready.asStateFlow()

    // accountId -> userId of the signed-in accounts, and their team ids.
    @Volatile private var accounts: Map<String, String> = emptyMap()
    @Volatile private var teamIds: Map<String, Set<String>> = emptyMap()

    // Accounts signing out: no node may (re)start for them until their
    // credentials are gone (a later sign-in starts afresh).
    private val suppressed = mutableSetOf<String>()
    @Volatile private var pass: Job? = null

    fun start() {
        scope.launch {
            val signedIn = auth.accounts
                .map { list -> list.filter { it.token != null && it.userId != null }.associate { it.id to it.userId!! } }
                .distinctUntilChanged()
            val teamSets = teams.serverGroups
                .map { groups -> groups.associate { g -> g.accountId to g.teams.map { it.id }.toSet() } }
                .distinctUntilChanged()
            combine(signedIn, teamSets) { a, t -> a to t }.collect { (a, t) ->
                synchronized(suppressed) { suppressed.retainAll(a.keys) }
                accounts = a
                teamIds = t
                wake.trySend(Unit)
            }
        }
        scope.launch {
            auth.accounts
                .map { list -> list.filter { it.token != null && it.userId != null }.associate { it.id to it.userId!! } }
                .distinctUntilChanged()
                .collectLatest(::followRootSights)
        }
        scope.launch { loop() }
        scope.launch { holderLoop() }
        registerNetworkCallback()
    }

    /** #EXP-2161 (member-space.json `rootMark`): what each account's synced
     *  sessions and agents say of every root. */
    private suspend fun followRootSights(accounts: Map<String, String>): Unit = coroutineScope {
        rootSights.keys.retainAll(accounts.keys)
        for ((accountId, userId) in accounts) {
            launch {
                try {
                    val db = dbs.database(accountId)
                    var own = emptySet<String>()
                    combine(db.sessionDao().observeRootFacts().distinctUntilChanged(), db.agentDefinitionDao().observeAll()) { rows, agents ->
                        val assistants = agents.associate { it.id to (it.isAssistant && it.ownerId == userId) }
                        rows.associate { it.id.lowercase() to sightOfRoot(it, assistants, userId) }
                    }.distinctUntilChanged().collect { sights ->
                        rootSights[accountId] = sights
                        val now = sights.filterValues { it == RootSight.Assistant }.keys
                        if (now != own) {
                            own = now
                            holderWake.trySend(Unit)
                        }
                    }
                } catch (err: CancellationException) {
                    throw err
                } catch (err: Exception) {
                    Log.w(TAG, "root sights: ${err.javaClass.simpleName}")
                }
            }
        }
    }

    /**
     * EXP-1531: the network may have changed (app foreground, a network back):
     * every running node re-probes and migrates its paths. Mobile OSes never
     * tell the native side, so a viewer would otherwise sit on a dead path
     * until QUIC's idle timeout.
     */
    fun networkChange(reason: String) {
        // EXP-1590: a node that failed to start retries now (the network that
        // just came back is usually why it failed), not on its backoff.
        if (failures > 0) wake.trySend(Unit)
        val running = nodes.values.filter { it.node != null }
        if (running.isEmpty()) return
        Log.i(TAG, "network change ($reason) -> ${running.size} node(s)")
        for (node in running) {
            scope.launch {
                try {
                    node.networkChange()
                } catch (err: CancellationException) {
                    throw err
                } catch (err: Throwable) {
                    Log.w(TAG, "eNet network change failed: ${err.javaClass.simpleName}")
                }
            }
        }
    }

    // The registration replays the CURRENT network at once (only when one
    // exists): that one is no change (SyncManager's same rule).
    private val sawFirstNetwork = AtomicBoolean(false)

    private fun registerNetworkCallback() {
        val manager = context.getSystemService(ConnectivityManager::class.java) ?: return
        runCatching {
            sawFirstNetwork.set(manager.activeNetwork == null)
            manager.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    if (!sawFirstNetwork.getAndSet(true)) return
                    networkChange("network-available")
                }
            })
        }.onFailure { Log.w(TAG, "network callback not registered: ${it.message}") }
    }

    /** This install's registry id for [accountId] once its node registered (the sealed writers' `installId`). */
    fun installId(accountId: String): String? = installIds[accountId]

    /**
     * #EDE-97 (sealed-content.json `clearTree`, holder `late`): this install's
     * id once its node registered, waiting up to [timeoutMs] for a node still
     * coming up (a pass runs now: it registers the install when it has none).
     * Null = no key holder within the wait (signed out, eNet off, refused).
     */
    suspend fun awaitInstallId(accountId: String, timeoutMs: Long): String? {
        installIds[accountId]?.let { return it }
        wake.trySend(Unit)
        return com.exponential.app.data.sealed.awaitWithin(timeoutMs, HOLDER_POLL_MS) { installIds[accountId] }
    }

    /**
     * [accountId]'s eNet node once it is [ready] (VAPP-33: the steer viewer's
     * carrier). EXP-1524: a node that only just started is not handed out: a
     * notification cold start dialed the device through it with an empty
     * allowlist and sat on the send timeout instead of retrying once ready.
     */
    fun peer(accountId: String): PeerNode? =
        if (accountId in _ready.value) nodes[accountId]?.node else null

    /**
     * #EDE-114: the install registry [accountId]'s node last loaded, per
     * team id (`installs.list`); empty before its first refresh.
     */
    fun registry(accountId: String): Map<String, List<TeamInstall>> =
        registries[accountId].orEmpty().filterKeys { it in teamIds[accountId].orEmpty() }

    /** #EDE-114: the user id [accountId] is signed in as (null = not signed in here). */
    fun userId(accountId: String): String? = accounts[accountId]

    /**
     * #EXP-1941: [accountId]'s tree-key holder, waiting up to [timeoutMs] for
     * one still starting (a call's claim). Null = none in time.
     */
    suspend fun awaitHolder(accountId: String, timeoutMs: Long): TreeKeyHolder? {
        holders[accountId]?.let { return it }
        wake.trySend(Unit)
        return com.exponential.app.data.sealed.awaitWithin(timeoutMs, HOLDER_POLL_MS) { holders[accountId] }
    }

    /**
     * #EXP-1941: a call's unthrottled pull of ONE root.
     * #EXP-1950 (install-trust.json `callCases`): a sealed call's key, from
     * this install's keyring only, by the rule (release 1: any kept key);
     * null = `no_key`.
     */
    suspend fun callTreeKey(accountId: String, rootId: String, epoch: Int): ByteArray? {
        if (keyLocked(accountId, rootId, epoch)) return null
        holders[accountId]?.let { return it.callSecret(rootId, epoch) }
        val held = SealedKeys.of(rootId)[epoch]?.copyOf()
        return if (identities.vault.identity(accountId, create = false) == null) held else trust.callKey(accountId, rootId, epoch, held)
    }

    /** Whether this key is locked ([com.exponential.app.data.sealed.TreeKeyVault.lock]): it opens old chats here at most. */
    fun keyLocked(accountId: String, rootId: String, epoch: Int): Boolean = treeKeys.vault.isLocked(accountId, rootId, epoch)

    /** Whether the chats kept on this device may be shown: not while it waits to be approved again. */
    fun showsStoredChats(accountId: String): Boolean = !treeKeys.vault.waits(accountId)

    /** Whether this device answers others from the chats it keeps: never again once its keys were locked. */
    fun sharesStoredChats(accountId: String): Boolean = !treeKeys.vault.hasLock(accountId)

    /** #EXP-1950 R2 + R3: whether a send seals to [publicKey] at [epoch] of the existing root [rootId]. */
    fun sealAllowed(accountId: String, rootId: String, publicKey: String, epoch: Int, vouch: com.exponential.app.data.sealed.Vouch?): Boolean =
        !keyLocked(accountId, rootId, epoch) && holders[accountId]?.sealAllowed(rootId, publicKey, epoch, vouch) ?: true

    /** #EXP-1950 R4 over a writer's readers: this install always, the others only where the rule wraps for them. */
    fun allowedTargets(accountId: String, targets: List<Pair<WrapTarget, String?>>): List<WrapTarget> =
        holders[accountId]?.allowed(targets) ?: targets.map { it.first }

    /**
     * #EXP-2123 (install-trust.json `keyMaker`): whether this install makes a
     * chat key for [accountId]: only once it is joined (an older server
     * counts as joined; a store not reconciled yet is reconciled first).
     */
    suspend fun makesKeys(accountId: String): Boolean {
        if (treeKeys.vault.allLocked(accountId)) return false
        holders[accountId]?.let { return it.makesKeys() }
        val installId = installIds[accountId] ?: return false
        return trust.makesKeys(accountId, installId)
    }

    /** #EXP-1950 `newRoot.makerRecord`: a key this install made is `verified`. */
    fun recordMadeKey(accountId: String, rootId: String, epoch: Int) {
        holders[accountId]?.recordMade(rootId, epoch)
    }

    /**
     * #EXP-1950: a new root's inline seal went unsigned (its root id was
     * unknown while sealing): its holder signs its wraps again, now.
     */
    fun resignNewRoot(accountId: String, rootId: String, epoch: Int, treePublicKey: String, targets: List<WrapTarget>) {
        holders[accountId]?.queueResign(rootId, epoch, treePublicKey, targets)
        wakeHolders()
    }

    /** Runs a holder pass now (a key was just created, or a screen lacks one). */
    fun wakeHolders() {
        holderWake.trySend(Unit)
    }

    private suspend fun holderLoop() {
        while (true) {
            withTimeoutOrNull(HOLDER_MS) {
                select<Unit> {
                    holderWake.onReceive { }
                    SealedKeys.missing.onReceive { }
                }
            }
            for (holder in holders.values.toList()) {
                try {
                    holder.pass()
                } catch (err: CancellationException) {
                    throw err
                } catch (err: Throwable) {
                    Log.w(TAG, "tree-key holder failed: ${err.javaClass.simpleName}")
                }
            }
        }
    }

    // EXP-1590: failed passes in a row (0 = the last pass went through).
    @Volatile private var failures = 0

    private suspend fun loop() {
        while (true) {
            withTimeoutOrNull(EnetRetry.waitMs(failures, REFRESH_MS)) { wake.receive() }
            val job = scope.launch { lock.withLock { failures = if (reconcile()) failures + 1 else 0 } }
            pass = job
            job.join()
        }
    }

    /** One pass over every account; true = something failed, retry soon. */
    private suspend fun reconcile(): Boolean {
        val wanted = accounts.filterKeys { id -> synchronized(suppressed) { id !in suppressed } }
        for (gone in nodes.keys - wanted.keys) stopQuietly(gone)
        // Cold start (sealed-content.json `coldStart`): EVERY account's cached
        // tree keys open its content now, before any registration (network)
        // of this pass, not after the accounts before it registered.
        SealedKeys.preload(treeKeys.vault, wanted.keys - nodes.keys)
        var failed = false
        for ((accountId, userId) in wanted) {
            try {
                val node = nodes[accountId] ?: newNode(accountId, userId)?.also { nodes[accountId] = it }
                if (node == null) {
                    failed = true
                    continue
                }
                if (node.installId == null) startAndRegister(accountId, node)
                node.installId?.let { id ->
                    installIds[accountId] = id
                    if (!holders.containsKey(accountId)) newHolder(accountId, id)?.let {
                        holders[accountId] = it
                        holderWake.trySend(Unit)
                    }
                }
                if (!node.refreshAccess(teamIds[accountId].orEmpty())) failed = true
                if (node.installId != null && node.node != null) _ready.value = _ready.value + accountId
            } catch (err: CancellationException) {
                throw err
            } catch (err: Throwable) {
                failed = true
                // EXP-1590: the message names the call that timed out ("register timed out").
                Log.w(TAG, "eNet node for an account failed: ${err.javaClass.simpleName}: ${err.message}")
            }
        }
        return failed
    }

    private fun newHolder(accountId: String, installId: String): TreeKeyHolder? {
        val identity = identities.vault.identity(accountId, create = false) ?: return null
        return TreeKeyHolder(
            accountId = accountId,
            installId = installId,
            installSecret = SealedFfi.installSecret(identity),
            crypto = SealedFfi,
            vault = treeKeys.vault,
            installPublic = base64Url(EnetFfi.x25519PublicOf(identity)),
            // #EXP-1950: every wrap it makes carries this install's signature.
            identity = identity,
            signer = WrapSignerFfi,
            // #EXP-1950: the pin store and the four rules, record-only.
            trust = trust,
            api = object : HolderApi {
                override suspend fun mine(installId: String, rootIds: List<String>?) =
                    withTimeoutOrNull(CALL_TIMEOUT_MS) { sessionKeys.mine(accountId, installId, rootIds) } ?: error("mine timed out")
                override suspend fun pending(installId: String) =
                    withTimeoutOrNull(CALL_TIMEOUT_MS) { sessionKeys.pending(accountId, installId) } ?: error("pending timed out")
                override suspend fun wrap(installId: String, wraps: List<PendingWrap>) {
                    withTimeoutOrNull(CALL_TIMEOUT_MS) { sessionKeys.wrap(accountId, installId, wraps) } ?: error("wrap timed out")
                }
                override suspend fun due(installId: String) =
                    withTimeoutOrNull(CALL_TIMEOUT_MS) { sessionKeys.due(accountId, installId) } ?: error("due timed out")
                override suspend fun create(input: CreateSessionKeyInput) {
                    withTimeoutOrNull(CALL_TIMEOUT_MS) { sessionKeys.create(accountId, input) } ?: error("create timed out")
                }
                override suspend fun publicKeys(rootIds: List<String>) =
                    withTimeoutOrNull(CALL_TIMEOUT_MS) { sessionKeys.publicKeys(accountId, rootIds) } ?: error("publicKeys timed out")
                override suspend fun resign(installId: String, wraps: List<ResignWrap>) =
                    withTimeoutOrNull(CALL_TIMEOUT_MS) { sessionKeys.resign(accountId, installId, wraps) } ?: error("resign timed out")
            },
        )
    }

    /** Every account on this phone, one whose sign-in ended too: its chat keys are its own. */
    private fun knownAccounts(): Set<String> = auth.accounts.value.map { it.id }.toSet()

    private fun newNode(accountId: String, userId: String): InstallNode? {
        val identity = identities.vault.identity(accountId, create = false) ?: run {
            // A new device key: chat keys kept under an earlier one are locked before it is made.
            if (!RegisterRefusal.lockForNewDeviceKey(accountId, knownAccounts(), treeKeys.vault, replaces = identities.vault.keeps(accountId))) {
                Log.w(TAG, "the chat keys could not be locked; no new device key yet")
                return null
            }
            identities.vault.identity(accountId)
        } ?: return null
        return InstallNode(
            userId = userId,
            identity = identity,
            crypto = EnetFfi,
            label = Build.MODEL,
            platform = "Android ${Build.VERSION.RELEASE}",
            register = { input -> withTimeoutOrNull(START_CALL_TIMEOUT_MS) { registerInstall(accountId, input) } ?: error("register timed out") },
            listTeam = { teamId ->
                val list = withTimeoutOrNull(START_CALL_TIMEOUT_MS) { api.list(accountId, teamId) } ?: error("list timed out")
                registries.compute(accountId) { _, teams -> teams.orEmpty() + (teamId to list) }
                list.map { it.endpointId }
            },
            startNode = { id -> FfiPeerNode.start(id) },
        )
    }

    /**
     * #EXP-2746: `installs.register`, bound to the phone's device row while
     * this phone runs sessions (a register without the deviceId would unbind
     * it). A row the server no longer knows (removed on the web) registers
     * unbound and is forgotten, never a failed node start.
     */
    private suspend fun registerInstall(accountId: String, input: RegisterInstallInput): String {
        val deviceId = phoneRunner.installDeviceId(accountId) ?: return api.register(accountId, input)
        return try {
            api.register(accountId, input.copy(deviceId = deviceId))
        } catch (err: TrpcException) {
            if (err.message != UNKNOWN_DEVICE) throw err
            phoneRunner.setBound(accountId, false)
            api.register(accountId, input)
        }
    }

    private suspend fun startAndRegister(accountId: String, node: InstallNode) {
        try {
            node.start()
        } catch (err: TrpcException) {
            // Only the server's own word ends this device key; the next pass
            // makes a fresh one. Nothing hands out a key from here on, the
            // chat keys are locked, then the device key goes.
            if (RegisterRefusal.endsDeviceKey(err)) {
                stopQuietly(accountId)
                if (!RegisterRefusal.apply(accountId, knownAccounts(), treeKeys.vault, identities.vault::forget)) {
                    Log.w(TAG, "the chat keys could not be locked; the device key stays")
                }
            }
            throw err
        }
    }

    private suspend fun stopQuietly(accountId: String) {
        _ready.value = _ready.value - accountId
        holders.remove(accountId)?.close()
        installIds.remove(accountId)
        registries.remove(accountId)
        val node = nodes.remove(accountId) ?: return
        try {
            node.stop()
        } catch (err: CancellationException) {
            throw err
        } catch (err: Throwable) {
            Log.w(TAG, "eNet node stop failed: ${err.javaClass.simpleName}")
        }
    }

    /**
     * Stops [accountId]'s node; [revoke] (an explicit sign-out of this
     * install) also revokes it in the registry; [forget] drops its identity.
     * Must be awaited BEFORE the account's credentials drop: the revoke
     * authenticates with them. Bounded, so sign-out never hangs on it.
     */
    suspend fun signOut(accountId: String, revoke: Boolean, forget: Boolean = revoke) {
        synchronized(suppressed) { suppressed.add(accountId) }
        pass?.cancelAndJoin()
        lock.withLock {
            val installId = nodes[accountId]?.installId
            stopQuietly(accountId)
            if (revoke) {
                withTimeoutOrNull(REVOKE_TIMEOUT_MS) {
                    try {
                        val id = installId ?: ownInstallId(accountId)
                        if (id != null) api.revoke(accountId, id)
                    } catch (err: CancellationException) {
                        throw err
                    } catch (err: Throwable) {
                        Log.w(TAG, "installs.revoke failed: ${err.javaClass.simpleName}")
                    }
                }
            }
            if (forget) {
                identities.vault.forget(accountId)
                trust.forget(accountId)
                SealedKeys.drop(treeKeys.vault.all(accountId).keys)
                treeKeys.vault.forget(accountId)
            }
        }
        wake.trySend(Unit)
    }

    /** This install's registry id for [accountId] when the node never registered in this process. */
    private suspend fun ownInstallId(accountId: String): String? {
        val identity = identities.vault.identity(accountId, create = false) ?: return null
        val endpointId = EnetFfi.endpointIdOf(identity)
        return api.mine(accountId).firstOrNull { it.endpointId == endpointId && it.revokedAt == null }?.installId
    }

    companion object {
        private const val TAG = "EnetNodes"
        /** #EXP-2746: `installs.register`'s refusal of a deviceId whose row is gone. */
        private const val UNKNOWN_DEVICE = "Unknown device"
        /** The allowlist refresh cadence (#VAPP-37: on start + every 10 minutes). */
        const val REFRESH_MS = 10 * 60 * 1000L
        /** The tree-key holder cadence (sealed-content.json: on start + every minute while online). */
        const val HOLDER_MS = 60 * 1000L
        /** #EDE-97: how often a writer waiting for its key holder looks again. */
        private const val HOLDER_POLL_MS = 250L
        private const val CALL_TIMEOUT_MS = 20_000L
        /** EXP-1590: register / list on the node's start path: a hung call gives
         *  way to a fast retry ([EnetRetry]) instead of holding the node down. */
        private const val START_CALL_TIMEOUT_MS = 8_000L
        private const val REVOKE_TIMEOUT_MS = 3_000L
    }
}

/**
 * EXP-1590: how long the node loop waits before its next pass. After a failed
 * pass it retries on a short backoff (a cold start's first `installs.register`
 * can time out while the network or the server is still waking), never a flat
 * minute: 1 s, 3 s, 10 s, 30 s, then every 60 s. A pass that went through
 * waits [refreshMs] (the allowlist refresh) or the next wake.
 */
internal object EnetRetry {
    val BACKOFF_MS = listOf(1_000L, 3_000L, 10_000L, 30_000L, 60_000L)

    fun waitMs(failures: Int, refreshMs: Long): Long =
        if (failures <= 0) refreshMs else BACKOFF_MS[minOf(failures, BACKOFF_MS.size) - 1]
}
