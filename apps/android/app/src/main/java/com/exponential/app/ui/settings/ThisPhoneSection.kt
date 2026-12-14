package com.exponential.app.ui.settings

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import at.exponential.phonerunner.ffi.LocalModelInfo
import com.exponential.app.data.phonerunner.PhoneRunnerCopy
import com.exponential.app.data.phonerunner.PhoneRunnerHost
import com.exponential.app.data.phonerunner.PhoneRunnerPayloads
import com.exponential.app.data.phonerunner.PhoneRunnerService
import com.exponential.app.data.phonerunner.PhoneRunnerSettings
import com.exponential.app.domain.DeviceModels
import com.exponential.app.domain.Prompts
import com.exponential.app.ui.components.ClaimedFailedActionToast
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.components.PickerValueRow
import com.exponential.app.ui.components.PromptAlert
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.SwitchRow
import com.exponential.app.ui.components.picker.Picker
import com.exponential.app.ui.components.picker.PickerItem
import com.exponential.app.ui.components.picker.PickerMode
import com.exponential.app.ui.session.DeviceModelsView
import com.exponential.app.ui.theme.glassGroup
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

/** #EXP-2746 (phone-runner.json UI): Settings > This phone's state and actions. */
@HiltViewModel
class ThisPhoneViewModel @Inject constructor(
    private val host: PhoneRunnerHost,
    private val settings: PhoneRunnerSettings,
) : ViewModel() {
    val limits: StateFlow<PhoneRunnerSettings.Limits> = settings.limits
    val status: StateFlow<String> = host.status
    val models: StateFlow<DeviceModels.Report?> = host.report
        .map { DeviceModels.parse(it) }
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure
    fun claimFailure(failure: FailedAction): Boolean = _failure.compareAndSet(failure, null)

    init {
        host.refreshModels()
        viewModelScope.launch {
            host.failures.collect { message -> _failure.value = FailedAction("download", "the model", message) }
        }
    }

    fun model(modelId: String): LocalModelInfo? = host.modelInfo(modelId)

    fun setEnabled(context: android.content.Context, enabled: Boolean) {
        settings.update { it.copy(enabled = enabled) }
        PhoneRunnerService.sync(context, enabled)
    }

    fun setOnlyWhileCharging(on: Boolean) = settings.update { it.copy(onlyWhileCharging = on) }
    fun setPauseWhenHot(on: Boolean) = settings.update { it.copy(pauseWhenHot = on) }
    fun setStopBelow(percent: Int) = settings.update { it.copy(minBatteryPercent = percent) }

    /** A DeviceModels action on this phone (download goes through the consent first). */
    fun command(action: String, modelId: String) {
        when (action) {
            "download", "retry" -> host.download(modelId)
            "activate" -> host.activate(modelId)
            DeviceModels.ACTION_REMOVE -> host.remove(modelId)
        }
    }
}

/** The consent dialog (`copy.consent*`): the size, the licence and the source, before any download. */
internal fun consentPrompt(model: LocalModelInfo): Prompts.Prompt = Prompts.Prompt(
    title = PhoneRunnerCopy.CONSENT_TITLE.replace("{name}", model.name),
    body = PhoneRunnerCopy.CONSENT_BODY
        .replace("{size}", DeviceModels.modelSize(model.bytes.toLong()))
        .replace("{licence}", model.licence),
    actions = listOf(
        Prompts.Action("cancel", PhoneRunnerCopy.CONSENT_CANCEL, Prompts.Role.Cancel),
        Prompts.Action("download", PhoneRunnerCopy.CONSENT_CONFIRM, Prompts.Role.Primary),
    ),
    focus = "download",
)

/**
 * Settings > This phone (phone-runner.json UI): Section `copy.section` with
 * the Switch `copy.run` and the Status row; the Models section
 * (device-models.json) over this phone's own report; Section `copy.limits`.
 */
@Composable
fun ThisPhoneSection(viewModel: ThisPhoneViewModel = hiltViewModel()) {
    val context = LocalContext.current
    val limits by viewModel.limits.collectAsStateWithLifecycle()
    val status by viewModel.status.collectAsStateWithLifecycle()
    val models by viewModel.models.collectAsStateWithLifecycle()
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    ClaimedFailedActionToast(failure, viewModel::claimFailure)
    var consent by remember { mutableStateOf<LocalModelInfo?>(null) }
    val notifications = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { }
    LaunchedEffect(limits.enabled) { if (limits.enabled) PhoneRunnerService.sync(context, true) }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.testTag(TestIds.SECTION)) {
        SectionHeader(PhoneRunnerCopy.SECTION)
        Column(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) {
            SwitchRow(
                title = PhoneRunnerCopy.RUN,
                checked = limits.enabled,
                onCheckedChange = { on ->
                    if (on && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                        ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
                    ) {
                        notifications.launch(Manifest.permission.POST_NOTIFICATIONS)
                    }
                    viewModel.setEnabled(context, on)
                },
                modifier = Modifier.testTag(TestIds.RUN),
            )
            PickerValueRow(
                label = PhoneRunnerCopy.STATUS,
                value = status,
                onClick = null,
                modifier = Modifier.testTag(TestIds.STATUS),
            )
        }
        DeviceModelsView(
            models = models,
            // The phone manages its own models: owner, online, capable; never
            // `local` (that adds the desktop's Open folder).
            ctx = DeviceModels.Context(local = false, owner = true, online = true, capable = true, device = PhoneRunnerCopy.SECTION),
            onCommand = { action, itemId, _ ->
                val modelId = PhoneRunnerPayloads.modelId(itemId)
                if (action == "download" || action == "retry") {
                    consent = viewModel.model(modelId)
                } else {
                    viewModel.command(action, modelId)
                }
            },
        )
    }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.testTag(TestIds.LIMITS)) {
        SectionHeader(PhoneRunnerCopy.LIMITS)
        Column(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) {
            SwitchRow(
                title = PhoneRunnerCopy.ONLY_WHILE_CHARGING,
                checked = limits.onlyWhileCharging,
                onCheckedChange = viewModel::setOnlyWhileCharging,
            )
            SwitchRow(
                title = PhoneRunnerCopy.PAUSE_WHEN_HOT,
                checked = limits.pauseWhenHot,
                onCheckedChange = viewModel::setPauseWhenHot,
            )
            val picked = PhoneRunnerCopy.STOP_BELOW_OPTIONS.firstOrNull { it == limits.minBatteryPercent } ?: limits.minBatteryPercent
            Picker(
                items = PhoneRunnerCopy.STOP_BELOW_OPTIONS.map { PickerItem(value = "$it", label = PhoneRunnerCopy.stopBelowLabel(it)) },
                mode = PickerMode.Single,
                value = setOf("$picked"),
                onChange = { values -> values.firstOrNull()?.toIntOrNull()?.let(viewModel::setStopBelow) },
                title = PhoneRunnerCopy.STOP_BELOW,
            ) { open ->
                PickerValueRow(
                    label = PhoneRunnerCopy.STOP_BELOW,
                    value = PhoneRunnerCopy.stopBelowLabel(picked),
                    onClick = open,
                    modifier = Modifier.testTag(TestIds.STOP_BELOW),
                )
            }
        }
    }
    consent?.let { model ->
        PromptAlert(
            prompt = consentPrompt(model),
            onDismiss = { consent = null },
            handlers = mapOf(
                "cancel" to { consent = null },
                "download" to {
                    viewModel.command("download", model.id)
                    consent = null
                },
            ),
            testTags = mapOf("download" to TestIds.CONSENT_CONFIRM),
        )
    }
}

private object TestIds {
    const val SECTION = "this-phone"
    const val RUN = "this-phone-run"
    const val STATUS = "this-phone-status"
    const val LIMITS = "this-phone-limits"
    const val STOP_BELOW = "this-phone-stop-below"
    const val CONSENT_CONFIRM = "this-phone-consent-download"
}
