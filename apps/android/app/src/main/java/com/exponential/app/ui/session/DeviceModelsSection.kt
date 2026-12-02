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
import com.exponential.app.domain.DeviceModels
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.components.ClaimedFailedActionToast
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.components.PromptAlert
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

// #EXP-2248 (fixtures/device-models.json): THE Models section of a device's
// settings, after the CI runner section, as the genUI tree web builds
// ([DeviceModels.tree], web `components/devices/device-models-section.tsx`).
// A phone is never the device itself (ctx.local false): every action queues
// a `devices.modelCommand`, the device runs it and re-reports through the
// synced row. Remove asks `copy.removeConfirm` first; a refused command =
// the error toast (feedback-states.json).

/** `devices.modelCommand` and its failure toast. */
@HiltViewModel
class DeviceModelsViewModel @Inject constructor(
    private val auth: AuthRepository,
    private val api: DevicesApi,
) : ViewModel() {

    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure
    fun claimFailure(failure: FailedAction): Boolean = _failure.compareAndSet(failure, null)

    fun command(deviceId: String, action: String, modelId: String) {
        val accountId = auth.activeAccountId.value ?: return
        viewModelScope.launch {
            runCatching { api.modelCommand(accountId, deviceId, action, modelId) }
                .onFailure { t ->
                    if (t is CancellationException) throw t
                    _failure.value = FailedAction(action, "the model", trpcErrorMessage(t, ""), retry = { command(deviceId, action, modelId) })
                }
        }
    }
}

/** The live section of [device] inside its settings sheet; nothing while
 *  the device never reported its models. */
@Composable
fun DeviceModelsSection(
    device: SteerDevice,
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
    )
    DeviceModelsView(
        models = device.models,
        ctx = ctx,
        onCommand = { action, modelId -> viewModel.command(device.deviceId, action, modelId) },
        modifier = modifier,
    )
}

/** The stateless section: [onCommand] gets (action, modelId), Remove only
 *  after its confirm. */
@Composable
fun DeviceModelsView(
    models: DeviceModels.Report?,
    ctx: DeviceModels.Context,
    onCommand: (action: String, modelId: String) -> Unit,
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
            onCommand(action, modelId)
        }
    }
    confirm?.let { (modelId, itemName) ->
        PromptAlert(
            prompt = DeviceModels.removePrompt(itemName),
            onDismiss = { confirm = null },
            handlers = mapOf(
                DeviceModels.ACTION_REMOVE to {
                    onCommand(DeviceModels.ACTION_REMOVE, modelId)
                    confirm = null
                },
            ),
            testTags = mapOf(DeviceModels.ACTION_REMOVE to "device-model-remove-confirm"),
        )
    }
}
