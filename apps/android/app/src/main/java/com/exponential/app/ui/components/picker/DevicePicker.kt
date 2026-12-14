package com.exponential.app.ui.components.picker

import androidx.compose.runtime.Composable
import com.exponential.app.ui.components.deviceIcon
import com.exponential.app.ui.components.deviceIconPick
import com.exponential.app.ui.icons.ExpIcons

/**
 * EXP-1029 contract, EXP-1021 implementation — the device picker: the machines a run may start on,
 * each by its device glyph (`DeviceIconUi`) + name, offline ones disabled
 * with the reason as the description. The composer, the trigger form
 * and the workflow runner row pick one.
 */
data class DevicePickerDevice(
    val id: String,
    val name: String,
    /** Contract `deviceIcon`; null = the kind default. */
    val icon: String? = null,
    /**
     * A headless `exponential` daemon rather than the IDE — its KIND default
     * is the server glyph, so the row cannot draw a laptop for a box in a
     * rack.
     */
    val isServer: Boolean = false,
    /** #EXP-2746: a phone; with no pick it wears `smartphone`
     *  (cloud-device.json `kindIcons`). */
    val phone: Boolean = false,
    /** A muted reason under the name (`Offline`, `Update to run workflows`). */
    val description: String? = null,
    val disabled: Boolean = false,
    /** #EXP-2161: the heading of its run of rows (a team's name). */
    val section: String? = null,
    /** #EXP-2161: the picked device's other row (it is listed under two teams). */
    val checked: Boolean = false,
    /** #EXP-2231: THE sandbox badge of a shared device; null = none. */
    val sandbox: com.exponential.app.domain.DeviceSandbox.Badge? = null,
)

fun devicePickerItems(devices: List<DevicePickerDevice>): List<PickerItem<String>> =
    devices.map { device ->
        PickerItem(
            value = device.id,
            label = device.name,
            description = device.description,
            disabled = device.disabled,
            // `deviceIcon` always resolves — a machine that never picked one
            // still draws its kind's default.
            icon = if (device.phone) {
                deviceIconPick(device.icon)?.let { ExpIcons.byName(it) }
                    ?: ExpIcons.byName(com.exponential.app.domain.CloudDevice.kindIcon("phone"))
                    ?: deviceIcon(device.icon, isServer = false)
            } else {
                deviceIcon(device.icon, isServer = device.isServer)
            },
            section = device.section,
            checked = if (device.checked) PickerChecked.All else null,
            tag = device.sandbox?.let { badge ->
                PickerTag(
                    badge.text,
                    warning = badge.warning,
                    shield = badge.kind == com.exponential.app.domain.DeviceSandbox.BADGE_SANDBOXED,
                )
            },
        )
    }

@Composable
fun DevicePicker(
    devices: List<DevicePickerDevice>,
    value: String?,
    onChange: (String) -> Unit,
    /** The sheet headline; the default names the picker. */
    title: String = "Device",
    /**
     * EXP-1021: the sheet CONTROLLED by the caller, for a picker that is a
     * state machine rather than a chip (the issue screens open theirs from a
     * properties sheet that has already closed).
     */
    open: Boolean? = null,
    onOpenChange: ((Boolean) -> Unit)? = null,
    trigger: @Composable (open: () -> Unit) -> Unit = {},
) {
    Picker(
        items = devicePickerItems(devices),
        mode = PickerMode.Single,
        value = setOfNotNull(value),
        onChange = { picked -> picked.firstOrNull()?.let(onChange) },
        emptyText = "No devices",
        title = title,
        open = open,
        onOpenChange = onOpenChange,
        trigger = trigger,
    )
}
