package com.exponential.app.data.phonerunner

import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import android.util.Log
import at.exponential.phonerunner.ffi.DownloadObserver
import at.exponential.phonerunner.ffi.EarlierLine
import at.exponential.phonerunner.ffi.HoldReason
import at.exponential.phonerunner.ffi.LocalModelInfo
import at.exponential.phonerunner.ffi.LocalRunner
import at.exponential.phonerunner.ffi.PhoneConditions
import at.exponential.phonerunner.ffi.PickupMessage
import at.exponential.phonerunner.ffi.PickupSession
import at.exponential.phonerunner.ffi.PickupStep
import at.exponential.phonerunner.ffi.TurnEvent
import at.exponential.phonerunner.ffi.TurnObserver
import at.exponential.phonerunner.ffi.holdReason
import at.exponential.phonerunner.ffi.modelsReport
import at.exponential.phonerunner.ffi.phoneSystem
import at.exponential.phonerunner.ffi.planPickup
import com.exponential.app.AppConstants
import com.exponential.app.data.api.InstallsApi
import com.exponential.app.data.api.PhoneRunnerApi
import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.MessageEntity
import com.exponential.app.data.db.perAccountQuery
import com.exponential.app.data.db.signedInAccountIds
import com.exponential.app.data.electric.MessageSnapshot
import com.exponential.app.data.electric.SessionRows
import com.exponential.app.data.enet.EnetFfi
import com.exponential.app.data.enet.EnetIdentityStore
import com.exponential.app.data.enet.EnetNodeManager
import com.exponential.app.data.enet.signedRegistration
import com.exponential.app.data.sealed.SealedContent
import com.exponential.app.data.sealed.SealedWriter
import com.exponential.app.domain.DomainContract
import dagger.hilt.android.qualifiers.ApplicationContext
import java.io.File
import java.time.Instant
import java.util.concurrent.ConcurrentHashMap
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

/**
 * #EXP-2746 (fixtures/phone-runner.json): THE phone runner of this app. While
 * `copy.run` is on ([PhoneRunnerService] holds it, in the background too) it
 * registers the phone as a `phone` device of every signed-in server (#EXP-2782), binds the
 * eNet install to that row, heartbeats every `heartbeatSeconds`, and runs the
 * sessions targeted at it one turn at a time with the on-device model. The
 * decisions (hold, pickup, the models block) are the shared Rust core's; this
 * host does the I/O: tRPC, the sealed reply, the sync store, the conditions.
 *
 * The models (consent, download, remove, the active one) are managed here
 * whether the switch is on or not (Settings > This phone).
 */
@Singleton
class PhoneRunnerHost @Inject constructor(
    @ApplicationContext private val context: Context,
    private val auth: AuthRepository,
    private val dbs: DatabaseHolder,
    private val api: PhoneRunnerApi,
    private val installs: InstallsApi,
    private val identities: EnetIdentityStore,
    private val nodes: dagger.Lazy<EnetNodeManager>,
    private val sealer: SealedWriter,
    private val sessionRows: SessionRows,
    private val messageSnapshot: MessageSnapshot,
    val settings: PhoneRunnerSettings,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** Loads JNA and the library on first use: only ever touched on [Dispatchers.IO]. */
    private val runner: LocalRunner by lazy {
        LocalRunner(File(context.noBackupFilesDir, "phone-runner").apply { mkdirs() }.absolutePath)
    }

    data class Download(val modelId: String, val received: Long, val total: Long)

    private val _models = MutableStateFlow<List<LocalModelInfo>>(emptyList())
    val models: StateFlow<List<LocalModelInfo>> = _models.asStateFlow()

    private val _download = MutableStateFlow<Download?>(null)
    val download: StateFlow<Download?> = _download.asStateFlow()

    /** The session whose turn runs now. */
    private val _running = MutableStateFlow<String?>(null)
    val running: StateFlow<String?> = _running.asStateFlow()

    private val _conditions = MutableStateFlow<PhoneConditions?>(null)
    val conditions: StateFlow<PhoneConditions?> = _conditions.asStateFlow()

    /** `models_report(...)` (devices.models), the same block the row carries. */
    private val _report = MutableStateFlow<String?>(null)
    val report: StateFlow<String?> = _report.asStateFlow()

    /** A failed model action (the section's toast). */
    private val _failures = MutableSharedFlow<String>(extraBufferCapacity = 4)
    val failures: SharedFlow<String> = _failures

    /** What the core says holds the phone now (null = it may run). */
    val hold: StateFlow<HoldReason?> = combine(settings.limits, _conditions) { limits, conditions ->
        conditions?.let { runCatching { holdReason(limits.record(), it) }.getOrNull() }
            ?: if (!limits.enabled) HoldReason.OFF else null
    }.flowOn(Dispatchers.IO).stateIn(scope, SharingStarted.Eagerly, null)

    /** The status line (`statusCopy`). */
    val status: StateFlow<String> = combine(settings.limits, _models, _running, hold) { limits, models, running, hold ->
        PhoneRunnerPayloads.statusLine(limits.enabled, PhoneRunnerPayloads.hasModel(models), running != null, hold)
    }.stateIn(scope, SharingStarted.Eagerly, PhoneRunnerCopy.Status.OFF)

    private var job: Job? = null
    private val beat = Channel<Unit>(Channel.CONFLATED)
    private val wake = Channel<Unit>(Channel.CONFLATED)

    /** A session whose step failed, and when it may be tried again. */
    private val backoff = ConcurrentHashMap<String, Long>()

    // What this process already did that the store may not show yet (the
    // background reads it every REFRESH_MS): a claimed session is no longer
    // queued, a consumed line no longer waits.
    private val claimedSessions: MutableSet<String> = ConcurrentHashMap.newKeySet()
    private val consumedLines: MutableSet<String> = ConcurrentHashMap.newKeySet()

    init {
        scope.launch {
            combine(_models, _download, settings.activeModel) { _, _, _ -> }.collect { refreshReport() }
        }
    }

    // ── the models ──

    /** The catalog with this phone's state (call on start and after every change). */
    fun refreshModels() {
        scope.launch { loadModels() }
    }

    private suspend fun loadModels() = withContext(Dispatchers.IO) {
        runCatching { runner.models(ramBytes().toULong()) }
            .onSuccess { _models.value = it }
            .onFailure { Log.w(TAG, "models: ${it.message}") }
    }

    private suspend fun refreshReport() = withContext(Dispatchers.IO) {
        val models = _models.value
        if (models.isEmpty()) return@withContext
        val download = _download.value
        _report.value = runCatching {
            modelsReport(
                models = models,
                downloading = download?.modelId,
                received = (download?.received ?: 0L).toULong(),
                active = activeModel(models),
                ramBytes = ramBytes().toULong(),
                freeBytes = context.noBackupFilesDir.usableSpace.toULong(),
            )
        }.getOrNull()
        beat.trySend(Unit)
    }

    private fun activeModel(models: List<LocalModelInfo>): String? =
        runCatching { runner.loadedModel() }.getOrNull()
            ?: PhoneRunnerPayloads.pickModel(null, settings.activeModel.value, models)

    fun modelInfo(modelId: String): LocalModelInfo? = _models.value.firstOrNull { it.id == modelId }

    /** After the consent dialog: `LocalRunner.accept`, then the download (with progress). */
    fun download(modelId: String) {
        if (_download.value != null) return
        _download.value = Download(modelId, 0, modelInfo(modelId)?.bytes?.toLong() ?: 0)
        scope.launch {
            try {
                runner.accept(modelId)
                var shown = -1L
                runner.download(modelId, object : DownloadObserver {
                    override fun onProgress(done: ULong, total: ULong): Boolean {
                        val step = if (total > 0u) (done * 100u / total).toLong() else 0L
                        if (step != shown) {
                            shown = step
                            _download.value = Download(modelId, done.toLong(), total.toLong())
                        }
                        return true
                    }
                })
                if (settings.activeModel.value == null) settings.setActiveModel(modelId)
            } catch (err: CancellationException) {
                throw err
            } catch (err: Throwable) {
                Log.w(TAG, "download: ${err.message}")
                _failures.tryEmit(reason(err))
            } finally {
                _download.value = null
                loadModels()
                wake.trySend(Unit)
            }
        }
    }

    fun activate(modelId: String) {
        settings.setActiveModel(modelId)
        refreshModels()
    }

    fun remove(modelId: String) {
        scope.launch {
            runCatching { runner.remove(modelId) }.onFailure { _failures.tryEmit(reason(it)) }
            if (settings.activeModel.value == modelId) settings.setActiveModel(null)
            loadModels()
        }
    }

    // ── the run ──

    /** Runs while the switch is on ([PhoneRunnerService]); idempotent. */
    fun start() {
        if (job?.isActive == true) return
        job = scope.launch {
            loadModels()
            run()
        }
    }

    fun stop() {
        job?.cancel()
        job = null
    }

    /** #EXP-2782 (no active account): the signed-in servers, now. */
    private fun signedIn(): List<String> = auth.accounts.value.filter { it.token != null }.map { it.id }

    /**
     * #EXP-2782: the phone is a device of EVERY signed-in server: one beat
     * tick and one pickup pass cover them all, and a server down or signed
     * out never stops the others.
     */
    private suspend fun run() = coroutineScope {
        val deviceId = settings.deviceId
        launch { conditionsLoop() }
        launch { heartbeatLoop(deviceId) }
        launch {
            perAccountQuery(auth, dbs) { it.sessionDao().observeOnDevice(deviceId, PhoneRunnerCopy.AGENT) }
                .distinctUntilChanged()
                .collect { wake.trySend(Unit) }
        }
        launch { signedInAccountIds(auth).collect { beat.trySend(Unit); wake.trySend(Unit) } }
        launch { hold.collect { wake.trySend(Unit) } }
        var refreshedAt = 0L
        while (true) {
            withTimeoutOrNull(PASS_MS) { wake.receive() }
            // In the background no shape runs: the phone's own sessions and
            // their new lines are read as subset snapshots.
            val now = System.currentTimeMillis()
            val refresh = now - refreshedAt >= REFRESH_MS
            if (refresh) refreshedAt = now
            for (accountId in signedIn()) {
                try {
                    pass(accountId, deviceId, refresh)
                } catch (err: CancellationException) {
                    throw err
                } catch (err: Throwable) {
                    Log.w(TAG, "pass ${accountId.take(8)}: ${err.javaClass.simpleName} ${err.message}")
                }
            }
        }
    }

    private suspend fun conditionsLoop() {
        while (true) {
            _conditions.value = readConditions()
            delay(CONDITIONS_MS)
        }
    }

    private fun readConditions(): PhoneConditions {
        val battery = context.getSystemService(BatteryManager::class.java)
        val sticky = runCatching { context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) }.getOrNull()
        val plugged = (sticky?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0) != 0
        val charging = plugged || battery?.isCharging == true
        val level = battery?.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY)?.takeIf { it in 0..100 }
            ?: sticky?.let { intent ->
                val l = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
                val s = intent.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
                if (l >= 0 && s > 0) l * 100 / s else null
            } ?: 100
        val power = context.getSystemService(PowerManager::class.java)
        val thermal = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) power?.currentThermalStatus ?: 0 else 0
        return PhoneConditions(
            charging = charging,
            batteryPercent = level.coerceIn(0, 100).toUByte(),
            lowPower = power?.isPowerSaveMode == true,
            thermal = PhoneRunnerPayloads.thermal(thermal),
        )
    }

    private fun doctor(): JsonObject {
        val limits = settings.limits.value
        val item = PhoneRunnerPayloads.doctorItem(limits.enabled, PhoneRunnerPayloads.hasModel(_models.value), _running.value != null, hold.value)
        return PhoneRunnerPayloads.doctor(Instant.now().toString(), item)
    }

    /** `devices.register` (again whenever the `local` agent comes or goes), else a heartbeat, every `heartbeatSeconds`, on every signed-in server. */
    private suspend fun heartbeatLoop(deviceId: String) {
        val beats = ServerBeats(
            register = { accountId, launch, hasModel ->
                val models = PhoneRunnerPayloads.modelsJson(_report.value)
                api.register(accountId, PhoneRunnerPayloads.register(deviceId, phoneName(), AppConstants.VERSION_NAME, launch, hasModel, doctor(), models))
                settings.setBound(accountId, true)
            },
            heartbeat = { accountId ->
                val models = PhoneRunnerPayloads.modelsJson(_report.value)
                api.heartbeat(accountId, PhoneRunnerPayloads.heartbeat(deviceId, listOfNotNull(_running.value), doctor(), models))
            },
            bind = { accountId -> bindInstall(accountId, deviceId) },
        )
        while (true) {
            beats.tick(signedIn(), PhoneRunnerPayloads.hasModel(_models.value)).forEach { (accountId, err) ->
                Log.w(TAG, "register/heartbeat ${accountId.take(8)}: ${err.message}")
            }
            withTimeoutOrNull(PhoneRunnerCopy.HEARTBEAT_SECONDS * 1000) { beat.receive() }
            // A change (a model, a turn, a server signed in) beats at once, but never faster than this.
            delay(BEAT_MIN_MS)
        }
    }

    /** The eNet install becomes a reader of the trees that run here (`installs.register` with the deviceId). */
    private suspend fun bindInstall(accountId: String, deviceId: String): Boolean = try {
        val userId = auth.accounts.value.firstOrNull { it.id == accountId }?.userId
        val identity = identities.vault.identity(accountId, create = false)
        if (userId == null || identity == null) {
            false
        } else {
            val input = signedRegistration(EnetFfi, identity, userId, Instant.now(), Build.MODEL, "Android ${Build.VERSION.RELEASE}")
            installs.register(accountId, input.copy(deviceId = deviceId))
            nodes.get().wakeHolders()
            true
        }
    } catch (err: CancellationException) {
        throw err
    } catch (err: Throwable) {
        Log.w(TAG, "install bind: ${err.message}")
        false
    }

    // ── the pickup ──

    private suspend fun pass(accountId: String, deviceId: String, refresh: Boolean) {
        if (_running.value != null) return
        if (!settings.limits.value.enabled) return
        val conditions = _conditions.value ?: return
        val db = dbs.database(accountId)
        if (refresh) sessionRows.onDevice(accountId, deviceId, PhoneRunnerCopy.AGENT)
        val sessions = db.sessionDao().observeOnDevice(deviceId, PhoneRunnerCopy.AGENT).first()
        if (sessions.isEmpty()) return
        val ids = sessions.map { it.id }
        if (refresh) runCatching { messageSnapshot.sessions(accountId, ids, pendingOnly = true) }
        val now = System.currentTimeMillis()
        val lines = db.messageDao().bySessions(ids).filter { it.consumedAt.isNullOrEmpty() && it.id !in consumedLines }
        val plan = planPickup(
            deviceId = deviceId,
            sessions = sessions
                .filter { (backoff[it.id] ?: 0L) <= now }
                .map { row ->
                    val status = if (row.id in claimedSessions && row.status == DomainContract.sessionStatusQueued) DomainContract.sessionStatusRunning else row.status
                    PickupSession(row.id, row.rootId.ifEmpty { null }, row.parentId, row.deviceId, row.cli, row.model, status)
                },
            messages = lines.map { PickupMessage(it.id, it.sessionId.orEmpty(), it.authorKind, cardKind(it.card), it.consumedAt) },
            running = emptyList(),
            limits = settings.limits.value.record(),
            conditions = conditions,
        )
        val step = plan.step ?: return
        runStep(accountId, deviceId, step)
    }

    private suspend fun runStep(accountId: String, deviceId: String, step: PickupStep) {
        val (sessionId, sessionModel) = when (step) {
            is PickupStep.Start -> step.sessionId to step.model
            is PickupStep.Continue -> step.sessionId to step.model
        }
        val db = dbs.database(accountId)
        val session = db.sessionDao().getById(sessionId) ?: return
        val rootId = session.rootId.ifEmpty { session.id }
        val model = PhoneRunnerPayloads.pickModel(sessionModel, settings.activeModel.value, _models.value) ?: return
        val holds = withContext(Dispatchers.IO) { runner.holds(sessionId) }
        if (!holds) runCatching { messageSnapshot.sessions(accountId, listOf(sessionId), pendingOnly = false) }
        val lines = db.messageDao().bySessions(listOf(sessionId))
        val queuedIds = when (step) {
            is PickupStep.Start -> lines.filter { isPersonLine(it) && it.consumedAt.isNullOrEmpty() && it.id !in consumedLines }.map { it.id }
            is PickupStep.Continue -> step.messageIds
        }
        val queued = lines.filter { it.id in queuedIds }
        val opened = queued.map { SealedContent.openMessage(rootId, it.body, null) }
        if (opened.any { it.locked != null }) {
            // The tree's key has not reached this install yet: ask, try later.
            nodes.get().wakeHolders()
            backoff[sessionId] = System.currentTimeMillis() + LOCKED_BACKOFF_MS
            return
        }
        val text = opened.joinToString("\n\n") { it.body.trim() }.trim()
        if (text.isEmpty()) {
            backoff[sessionId] = System.currentTimeMillis() + LOCKED_BACKOFF_MS
            return
        }
        val earlier = if (holds) {
            emptyList()
        } else {
            lines
                .filter { it.id !in queuedIds && cardKind(it.card) == null }
                .filter { isPersonLine(it) && (!it.consumedAt.isNullOrEmpty() || it.id in consumedLines) || it.authorKind == DomainContract.messageAuthorKindAgent }
                .takeLast(EARLIER_LINES)
                .mapNotNull { line ->
                    val body = SealedContent.openMessage(rootId, line.body, null).takeIf { it.locked == null }?.body?.trim()
                    body?.takeIf { it.isNotEmpty() }?.let { EarlierLine(isPersonLine(line), it) }
                }
        }

        _running.value = sessionId
        beat.trySend(Unit)
        var claimed = false
        try {
            withContext(Dispatchers.IO) { runner.load(model) }
            refreshReport()
            when (step) {
                is PickupStep.Start -> {
                    api.claim(accountId, sessionId, deviceId)
                    claimed = true
                    claimedSessions += sessionId
                    consumedLines += queuedIds
                    // The claim delivered the first line; the rest are this turn's too.
                    runCatching { api.consume(accountId, sessionId, queuedIds) }
                }
                is PickupStep.Continue -> {
                    api.consume(accountId, sessionId, queuedIds)
                    claimed = true
                    consumedLines += queuedIds
                }
            }
            api.report(accountId, sessionId, deviceId, status = DomainContract.sessionStatusRunning, busy = true)
            val body = when (val end = turn(sessionId, earlier, text)) {
                is TurnEvent.Ended -> end.reply.trim()
                is TurnEvent.Error -> PhoneRunnerCopy.FAILED + end.message
                else -> ""
            }
            if (body.isNotEmpty()) api.reply(accountId, sessionId, sealer.sealReply(accountId, rootId, body))
        } catch (err: CancellationException) {
            withContext(NonCancellable) { runCatching { runner.stop(sessionId) } }
            throw err
        } catch (err: Throwable) {
            Log.w(TAG, "turn ${sessionId.take(8)}: ${err.javaClass.simpleName} ${err.message}")
            backoff[sessionId] = System.currentTimeMillis() + FAILED_BACKOFF_MS
        } finally {
            withContext(NonCancellable) {
                if (claimed) {
                    runCatching { api.report(accountId, sessionId, deviceId, status = DomainContract.sessionStatusIdle, busy = false) }
                }
                _running.value = null
                beat.trySend(Unit)
                wake.trySend(Unit)
            }
        }
    }

    /** One turn: the `Ended` (or first `Error`) event. */
    private suspend fun turn(sessionId: String, earlier: List<EarlierLine>, text: String): TurnEvent {
        val end = CompletableDeferred<TurnEvent>()
        val observer = object : TurnObserver {
            override fun onEvent(event: TurnEvent) {
                if (event is TurnEvent.Ended || event is TurnEvent.Error) end.complete(event)
            }
        }
        withContext(Dispatchers.IO) { runner.send(sessionId, phoneSystem(), earlier, text, observer) }
        return end.await()
    }

    private fun isPersonLine(line: MessageEntity): Boolean =
        line.authorKind == DomainContract.messageAuthorKindUser && cardKind(line.card) == null

    private fun phoneName(): String =
        runCatching { Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME) }.getOrNull()
            ?.takeIf { it.isNotBlank() } ?: Build.MODEL

    private fun ramBytes(): Long {
        val info = ActivityManager.MemoryInfo()
        context.getSystemService(ActivityManager::class.java)?.getMemoryInfo(info)
        return info.totalMem
    }

    companion object {
        private const val TAG = "PhoneRunner"
        private const val PASS_MS = 5_000L
        private const val REFRESH_MS = 15_000L
        private const val CONDITIONS_MS = 15_000L
        private const val BEAT_MIN_MS = 2_000L
        private const val LOCKED_BACKOFF_MS = 20_000L
        private const val FAILED_BACKOFF_MS = 60_000L
        private const val EARLIER_LINES = 20

        /** A message's card kind (a card-less line = null). */
        internal fun cardKind(card: String?): String? {
            if (card.isNullOrBlank() || card == "null") return null
            val parsed = runCatching { Json.parseToJsonElement(card) as? JsonObject }.getOrNull() ?: return "card"
            return (parsed["kind"] as? JsonPrimitive)?.contentOrNull ?: "card"
        }

        internal fun reason(err: Throwable): String = when (err) {
            is at.exponential.phonerunner.ffi.RunnerException.Failed -> err.reason
            is TrpcException -> err.message.orEmpty()
            else -> err.message ?: err.javaClass.simpleName
        }
    }
}
