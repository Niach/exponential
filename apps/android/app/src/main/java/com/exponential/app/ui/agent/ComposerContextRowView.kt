package com.exponential.app.ui.agent

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.ComposerContextRow
import com.exponential.app.ui.components.GenUiSelect
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

// #EXP-2668 (composer-context-row.json): the composer's CONTEXT ROW, a quiet
// line UNDER the card: the team scope on the left ([start], THE ScopeSelect
// with the subtle trigger), the device then the login on the right. Every
// value is THE genUI Select (`triggerVariant: subtle`, its phone sheet titled
// `copy.<id>Title`); a value the composer cannot change is the same Select
// `readOnly`. The team keeps its label, the right values ellipsize; each
// value's hit box is 44dp tall.

/** One option of a context value (a device, a login). */
@Immutable
data class ContextOption(
    val value: String,
    val label: String,
    /** An icon name the genUI host resolves (a device's `deviceIcon`). */
    val icon: String? = null,
    /** A muted reason under the label (a refusal, a health badge). */
    val description: String? = null,
    val disabled: Boolean = false,
)

/** One right-half value: its options, the chosen one, editable or read. */
@Immutable
data class ContextSelect(
    val options: List<ContextOption>,
    val value: String?,
    /** What it reads with nothing chosen (`copy.noDevice`, the CLI's name). */
    val placeholder: String,
    val readOnly: Boolean,
    val onPick: (String) -> Unit = {},
)

/** The Select node's props for [select]. */
internal fun contextSelectProps(name: String, title: String, select: ContextSelect): JsonObject = buildJsonObject {
    put("triggerVariant", "subtle")
    put("name", name)
    put("label", title)
    put("title", title)
    put("placeholder", select.placeholder)
    put("value", select.value?.takeIf { id -> select.options.any { it.value == id } } ?: "")
    if (select.readOnly) put("readOnly", true)
    put(
        "options",
        JsonArray(
            select.options.map { option ->
                buildJsonObject {
                    put("label", option.label)
                    put("value", option.value)
                    option.icon?.let { put("icon", it) }
                    option.description?.let { put("description", it) }
                    if (option.disabled) put("disabled", true)
                }
            },
        ),
    )
}

/**
 * The row: [start] (the scope pick, null = no team value), [device] and
 * [account] (null = not shown). [enabled] false while a send is in flight;
 * [onOpenChange] reports a value's sheet opening / closing (by its name).
 */
@Composable
internal fun ComposerContextRowView(
    start: (@Composable () -> Unit)?,
    device: ContextSelect?,
    account: ContextSelect?,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onOpenChange: (name: String, open: Boolean) -> Unit = { _, _ -> },
) {
    if (start == null && device == null && account == null) return
    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = 4.dp)
            .testTag(ComposerContextRow.TEST_ID_ROW),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (start != null) {
            // The team keeps its label: it never shrinks.
            Box(
                modifier = Modifier
                    .heightIn(min = ComposerContextRow.TOUCH_TARGET.dp)
                    .testTag(ComposerContextRow.TEST_ID_START),
                contentAlignment = Alignment.CenterStart,
            ) { start() }
        }
        Spacer(Modifier.weight(1f))
        device?.let {
            ContextValue(
                name = "device",
                title = ComposerContextRow.COPY_DEVICE_TITLE,
                select = it,
                enabled = enabled,
                testTag = ComposerContextRow.TEST_ID_DEVICE,
                onOpenChange = { onOpenChange("device", it) },
                modifier = Modifier.weight(1f, fill = false),
            )
        }
        account?.let {
            ContextValue(
                name = "account",
                title = ComposerContextRow.COPY_ACCOUNT_TITLE,
                select = it,
                enabled = enabled,
                testTag = ComposerContextRow.TEST_ID_ACCOUNT,
                onOpenChange = { onOpenChange("account", it) },
                modifier = Modifier.weight(1f, fill = false),
            )
        }
    }
}

@Composable
private fun ContextValue(
    name: String,
    title: String,
    select: ContextSelect,
    enabled: Boolean,
    testTag: String,
    onOpenChange: (Boolean) -> Unit,
    modifier: Modifier,
) {
    val props = remember(name, title, select.options, select.value, select.placeholder, select.readOnly) {
        contextSelectProps(name, title, select)
    }
    val pick = rememberUpdatedState(select.onPick)
    Box(
        modifier = modifier
            .heightIn(min = ComposerContextRow.TOUCH_TARGET.dp)
            .testTag(testTag),
        contentAlignment = Alignment.CenterEnd,
    ) {
        GenUiSelect(
            surfaceId = "composer-context-$name",
            props = props,
            onChange = { raw -> if (raw.isNotEmpty() && raw != select.value) pick.value(raw) },
            enabled = enabled,
            onOpenChange = onOpenChange,
            node = name,
        )
    }
}

/** The launch composer's machines as context options (THE device picker's rows). */
internal fun steerDeviceOptions(devices: List<com.exponential.app.data.api.SteerDevice>): List<ContextOption> =
    devices.map { device ->
        ContextOption(
            value = device.deviceId,
            label = com.exponential.app.ui.components.deviceOptionLabel(device),
            icon = com.exponential.app.ui.components.deviceIconName(device.icon, device.isServer),
        )
    }

/** THE device picker's rows (a session's move, an editor's pick) as context options. */
internal fun devicePickerOptions(devices: List<com.exponential.app.ui.components.picker.DevicePickerDevice>): List<ContextOption> =
    devices.map { device ->
        ContextOption(
            value = device.id,
            label = device.name,
            icon = com.exponential.app.ui.components.deviceIconName(device.icon, device.isServer),
            description = device.description,
            disabled = device.disabled,
        )
    }

/** THE account picker's rows (health badge, a refused login disabled) as context options. */
internal fun accountContextOptions(options: List<com.exponential.app.ui.components.picker.AccountPickerOption>): List<ContextOption> =
    options.map { ContextOption(value = it.key, label = it.email, description = it.healthNote, disabled = it.disabled) }

/** A value with nothing to pick: the placeholder alone, read-only. */
internal fun readOnlyContext(label: String?, placeholder: String, icon: String? = null): ContextSelect =
    if (label.isNullOrEmpty()) {
        ContextSelect(emptyList(), null, placeholder, readOnly = true)
    } else {
        ContextSelect(listOf(ContextOption("current", label, icon)), "current", placeholder, readOnly = true)
    }

/**
 * #EXP-2668 (`read`): an agent's (the Assistant's) own device and login,
 * off its definition: the device's name from presence, else its synced row;
 * the login's email from that device's report, else the CLI's name.
 */
internal fun agentReadContext(
    definition: com.exponential.app.data.db.AgentDefinitionEntity?,
    online: List<com.exponential.app.data.api.SteerDevice>,
    synced: List<com.exponential.app.data.db.DeviceEntity>,
): Pair<ContextSelect, ContextSelect> {
    val picks = definition?.runnerDefaults
    val deviceId = picks?.deviceId?.takeIf { it.isNotEmpty() }
    val live = online.firstOrNull { it.deviceId == deviceId }
    val row = synced.firstOrNull { it.deviceId == deviceId }
    val device = when {
        live != null -> readOnlyContext(
            com.exponential.app.ui.components.deviceOptionLabel(live),
            ComposerContextRow.COPY_NO_DEVICE,
            com.exponential.app.ui.components.deviceIconName(live.icon, live.isServer),
        )
        row != null -> readOnlyContext(
            row.label.ifBlank { row.deviceId },
            ComposerContextRow.COPY_NO_DEVICE,
            com.exponential.app.ui.components.deviceIconName(row.icon, row.kind == com.exponential.app.data.api.SteerDevice.KIND_SERVER),
        )
        else -> readOnlyContext(null, ComposerContextRow.COPY_NO_DEVICE)
    }
    val cli = picks?.cli?.takeIf { it.isNotEmpty() } ?: com.exponential.app.ui.components.DEFAULT_AGENT
    val email = live?.let { com.exponential.app.ui.components.accountOptionsFor(it, com.exponential.app.ui.components.availableAgentsFor(it)) }
        ?.firstOrNull { it.agent == cli && it.id == picks?.account }?.email
    return device to readOnlyContext(email, com.exponential.app.ui.components.agentLabel(cli))
}
