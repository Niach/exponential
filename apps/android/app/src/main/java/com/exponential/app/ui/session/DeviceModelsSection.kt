package com.exponential.app.ui.session

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.DevicesApi
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.domain.DeviceModels
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.components.ClaimedFailedActionToast
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.components.PromptAlert
import com.exponential.app.ui.steer.steerDeviceFlow
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

// #EXP-2248 (fixtures/device-models.json): THE Models section of a device's
// settings, after the CI runner section, as the genUI tree web builds
// ([DeviceModels.tree], web `components/devices/device-models-section.tsx`).
// A phone is never the device itself (ctx.local false): every action queues
// a `devices.modelCommand`, the device runs it and re-reports through the
// synced row. Remove asks `copy.removeConfirm` first; a refused command =
// the error toast (feedback-states.json). #EXP-2302: on the viewer's OWN
// device the private `ui` items come back through `devices.privateModels`
// and the other own devices' imported models show as peer rows, whose
// Download sends `fromDeviceId`.

/** #EXP-2302 (device-models.json STORAGE + PEERS): what the viewer feeds
 *  the views for [device]: its report with the private `ui` items put back
 *  (OWN devices only) and the viewer's OTHER own devices as peers (their
 *  reports merged the same way). A teammate's device: the synced report as
 *  is, no peers. */
data class OwnerModels(val models: DeviceModels.Report?, val peers: List<DeviceModels.Peer>?)

fun ownerModels(
    device: SteerDevice,
    ownDevices: List<SteerDevice>,
    private: Map<String, List<DeviceModels.Item>>,
): OwnerModels {
    if (!device.isMine) return OwnerModels(device.models, null)
    val peers = ownDevices
        .filter { it.isMine && it.deviceId != device.deviceId }
        .map { peer ->
            DeviceModels.Peer(
                deviceId = peer.deviceId,
                device = peer.deviceLabel.ifBlank { peer.deviceId },
                online = peer.online,
                models = DeviceModels.withPrivate(peer.models, private[peer.deviceId]),
            )
        }
    return OwnerModels(DeviceModels.withPrivate(device.models, private[device.deviceId]), peers)
}

/** `devices.modelCommand` and its failure toast; #EXP-2302: the viewer's
 *  own devices and their private `ui` items (`devices.privateModels`). */
@HiltViewModel
class DeviceModelsViewModel @Inject constructor(
    private val auth: AuthRepository,
    private val api: DevicesApi,
    holder: DatabaseHolder,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)
    /** #EXP-2782: the viewer's userId on this screen's server. */
    private val screenUserId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenUserId(auth, screenAccountId)


    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure
    fun claimFailure(failure: FailedAction): Boolean = _failure.compareAndSet(failure, null)

    /** The viewer's own devices (the peers' source). */
    val ownDevices: StateFlow<List<SteerDevice>> =
        steerDeviceFlow(accountDatabaseFlow(screenAccountId, holder), flowOf(null), screenUserId, allTeams = true)
            .map { list -> list.orEmpty().filter { it.isMine } }
            .flowOn(Dispatchers.Default)
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    private val _private = MutableStateFlow<Map<String, List<DeviceModels.Item>>>(emptyMap())
    /** deviceId → the private `ui` items of the caller's devices. */
    val privateModels: StateFlow<Map<String, List<DeviceModels.Item>>> = _private

    private var following: Job? = null

    /** While a sheet shows: refetch the private items whenever one of the
     *  viewer's own reports (or its presence) changes. A failed read keeps
     *  the last answer (the rows simply lack the private models). */
    fun follow() {
        if (following?.isActive == true) return
        following = viewModelScope.launch {
            ownDevices
                .map { list -> list.map { Triple(it.deviceId, it.models, it.online) } }
                .distinctUntilChanged()
                .collectLatest { refreshPrivate() }
        }
    }

    fun unfollow() {
        following?.cancel()
        following = null
    }

    private suspend fun refreshPrivate() {
        val accountId = screenAccountId.value ?: return
        runCatching { api.privateModels(accountId) }
            .onSuccess { _private.value = it }
            .onFailure { t -> if (t is CancellationException) throw t }
    }

    fun command(deviceId: String, action: String, modelId: String, fromDeviceId: String? = null) {
        val accountId = screenAccountId.value ?: return
        viewModelScope.launch {
            runCatching { api.modelCommand(accountId, deviceId, action, modelId, fromDeviceId) }
                .onFailure { t ->
                    if (t is CancellationException) throw t
                    _failure.value = FailedAction(action, "the model", trpcErrorMessage(t, ""), retry = { command(deviceId, action, modelId, fromDeviceId) })
                }
        }
    }
}

/** The live section of [device] inside its settings sheet; nothing while
 *  the device never reported its models. [owned] = [ownerModels]. */
@Composable
fun DeviceModelsSection(
    device: SteerDevice,
    owned: OwnerModels,
    modifier: Modifier = Modifier,
    viewModel: DeviceModelsViewModel = hiltViewModel(),
) {
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    ClaimedFailedActionToast(failure, viewModel::claimFailure)
    val ctx = DeviceModels.Context(
        local = false,
        owner = device.isMine,
        online = device.online,
        capable = device.caps.orEmpty().contains(DeviceModels.CAP),
        device = device.deviceLabel.ifBlank { device.deviceId },
        peers = owned.peers,
    )
    DeviceModelsView(
        models = owned.models,
        ctx = ctx,
        onCommand = { action, modelId, fromDeviceId -> viewModel.command(device.deviceId, action, modelId, fromDeviceId) },
        modifier = modifier,
    )
}

/** The stateless section: [onCommand] gets (action, modelId, fromDeviceId
 *  (a peer row's Download: its source, #EXP-2302; else null)), Remove only
 *  after its confirm. */
@Composable
fun DeviceModelsView(
    models: DeviceModels.Report?,
    ctx: DeviceModels.Context,
    onCommand: (action: String, modelId: String, fromDeviceId: String?) -> Unit,
    modifier: Modifier = Modifier,
) {
    val view = remember(models, ctx) { DeviceModels.view(models, ctx) } ?: return
    val tree = remember(view) { DeviceModels.tree(view) }
    var confirm by remember { mutableStateOf<Pair<String, String>?>(null) }
    CiSurface(
        surfaceId = "device-models",
        tree = tree,
        modifier = modifier.fillMaxWidth().testTag(DeviceModels.TestIds.SECTION),
    ) { name, context, payload ->
        val (action, modelId) = DeviceModels.eventAction(name, context, payload) ?: return@CiSurface
        if (action == DeviceModels.ACTION_REMOVE) {
            val item = models?.items?.firstOrNull { it.id == modelId }
            confirm = modelId to (item?.name ?: modelId)
        } else {
            val source = view.groups.firstNotNullOfOrNull { g -> g.rows.firstOrNull { it.id == modelId } }?.source
            onCommand(action, modelId, source?.deviceId?.takeIf { action == "download" })
        }
    }
    confirm?.let { (modelId, itemName) ->
        PromptAlert(
            prompt = DeviceModels.removePrompt(itemName),
            onDismiss = { confirm = null },
            handlers = mapOf(
                DeviceModels.ACTION_REMOVE to {
                    onCommand(DeviceModels.ACTION_REMOVE, modelId, null)
                    confirm = null
                },
            ),
            testTags = mapOf(DeviceModels.ACTION_REMOVE to "device-model-remove-confirm"),
        )
    }
}
