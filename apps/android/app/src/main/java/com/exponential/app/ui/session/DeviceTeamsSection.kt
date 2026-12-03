package com.exponential.app.ui.session

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.data.scope.ScopeSource
import com.exponential.app.domain.DeviceSandbox
import com.exponential.app.domain.DeviceSharing
import com.exponential.app.domain.MemberSpace
import com.exponential.app.domain.Prompts
import com.exponential.app.domain.ScopePicker
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.components.OptionGroup
import com.exponential.app.ui.components.PromptAlert
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.scope.ScopePickerSheet
import com.exponential.app.ui.scope.ScopePill
import com.exponential.app.ui.theme.TextEmphasis

// #EXP-2305 (device-sharing.json, web `devices/device-teams.tsx`): THE Teams
// section of a device's settings: Sessions, CI and Members' Assistants, each
// a settings row whose trailing control is the scope picker pill in its
// device arm (scope-picker.json `devicePick`). A change asks
// [DeviceSharing.deviceTeamsConfirm]'s confirms (removal first), then writes.
// Rendered off the synced row (no optimistic state).

private data class PendingTeams(
    val row: DeviceSharing.RowId,
    val prev: List<String>,
    val next: List<String>,
    val asks: List<DeviceSharing.Confirm>,
)

@Composable
internal fun DeviceTeamsSection(
    device: SteerDevice,
    teamRows: List<TeamEntity>,
    busy: Boolean,
    onWrite: (row: DeviceSharing.RowId, prev: List<String>, next: List<String>) -> Unit,
    modifier: Modifier = Modifier,
) {
    val ordered = remember(teamRows) { DeviceSharing.deviceTeamOrder(teamRows, { it.id }, { it.name }) }
    val teams = remember(ordered) { ordered.map { ScopePicker.Team(it.id, it.name) } }
    val section = DeviceSharing.deviceTeamsSection(mine = device.isMine, teams = teams.size)
    if (section == DeviceSharing.Section.Hidden) return

    var pending by remember(device.rowId) { mutableStateOf<PendingTeams?>(null) }
    var open by remember(device.rowId) { mutableStateOf<DeviceSharing.RowId?>(null) }

    val sets = mapOf(
        DeviceSharing.RowId.Sessions to device.sharedTeamIds,
        DeviceSharing.RowId.Ci to device.runnerTeamIds,
        DeviceSharing.RowId.Assistants to device.assistantTeamIds,
    )
    val optIn = MemberSpace.optInRow(checked = false, kind = device.kind, doctor = device.doctor)
    val rows = DeviceSharing.deviceTeamRows(
        kind = device.kind,
        platform = device.platform,
        sharedTeamIds = device.sharedTeamIds,
        assistantsDisabled = if (optIn.disabled) optIn.detail.orEmpty() else null,
        teamIds = teams.map { it.id },
    )
    fun optionsOf(row: DeviceSharing.Row): List<ScopePicker.Team> =
        row.options?.let { ids -> teams.filter { it.id in ids } } ?: teams
    fun checkedOf(row: DeviceSharing.Row): List<String> {
        val options = optionsOf(row).map { it.id }.toSet()
        return sets.getValue(row.id).filter { it in options }
    }

    fun change(row: DeviceSharing.RowId, prev: List<String>, next: List<String>) {
        val asks = DeviceSharing.deviceTeamsConfirm(
            row = row,
            prev = prev,
            next = next,
            sharedTeamIds = device.sharedTeamIds,
            sandbox = device.sandbox,
            teams = teams,
        )
        if (asks.isNotEmpty()) {
            open = null
            pending = PendingTeams(row, prev, next, asks)
        } else {
            onWrite(row, prev, next)
        }
    }

    // One confirm at a time (removal first); the last one writes.
    fun answer() {
        val current = pending ?: return
        val rest = current.asks.drop(1)
        if (rest.isNotEmpty()) {
            pending = current.copy(asks = rest)
        } else {
            pending = null
            onWrite(current.row, current.prev, current.next)
        }
    }

    Column(modifier.testTag(DeviceSharing.TestIds.SECTION)) {
        SectionHeader(DeviceSharing.Copy.SECTION, modifier = Modifier.padding(horizontal = 16.dp))
        if (section == DeviceSharing.Section.NoTeams) {
            Text(
                DeviceSharing.Copy.NO_TEAMS,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                modifier = Modifier.padding(horizontal = 32.dp, vertical = 2.dp),
            )
        } else {
            OptionGroup {
                rows.forEachIndexed { index, row ->
                    if (index > 0) GroupDivider()
                    val options = optionsOf(row)
                    val checked = checkedOf(row)
                    val enabled = !row.disabled && !busy
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 12.dp)
                            .testTag(DeviceSharing.TestIds.of(row.id)),
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                DeviceSharing.label(row.id),
                                style = MaterialTheme.typography.bodyLarge,
                                color = MaterialTheme.colorScheme.onSurface.copy(
                                    alpha = if (row.disabled) TextEmphasis.Quaternary else TextEmphasis.Primary,
                                ),
                            )
                            Text(
                                row.description ?: DeviceSharing.description(row.id),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurface.copy(
                                    alpha = if (row.disabled) TextEmphasis.Quaternary else TextEmphasis.Secondary,
                                ),
                            )
                        }
                        Spacer(Modifier.width(12.dp))
                        ScopePill(
                            ScopePicker.deviceLabel(options, checked),
                            onClick = { open = row.id },
                            enabled = enabled,
                            description = options.filter { it.id in checked }.joinToString(", ") { it.name }
                                .ifEmpty { ScopePicker.deviceLabel(options, checked) },
                            testTag = "${DeviceSharing.TestIds.of(row.id)}-pill",
                            modifier = Modifier.widthIn(max = 160.dp),
                        )
                    }
                }
            }
        }
    }

    // The open picker: a bottom sheet, the device arm (stays open, Done closes).
    val openRow = rows.firstOrNull { it.id == open && !it.disabled }
    if (openRow != null) {
        val options = optionsOf(openRow)
        val source = ScopeSource(
            world = ScopePicker.World(options, emptyList()),
            teamIcons = ordered.associate { it.id to it.iconUrl },
        )
        val checked = checkedOf(openRow)
        ScopePickerSheet(
            source = source,
            mode = ScopePicker.Mode.TEAM,
            value = ScopePicker.Value(teamIds = checked),
            onPick = {},
            onDismiss = { open = null },
            checked = checked,
            onToggle = { next -> if (!busy) change(openRow.id, checked, next.orEmpty()) },
            title = DeviceSharing.label(openRow.id),
            device = true,
        )
    }

    when (val ask = pending?.asks?.firstOrNull()) {
        is DeviceSharing.Confirm.Share -> PromptAlert(
            prompt = DeviceSandbox.sharePrompt(ask.team),
            onDismiss = { pending = null },
            handlers = mapOf(DeviceSandbox.ACTION_SHARE to ::answer),
            testTags = mapOf(DeviceSandbox.ACTION_SHARE to "device-sandbox-share-confirm"),
        )
        is DeviceSharing.Confirm.Unshare -> PromptAlert(
            prompt = Prompts.UnshareDevice.prompt(ask.team),
            onDismiss = { pending = null },
            handlers = mapOf("unshare" to ::answer),
            testTags = mapOf("unshare" to "device-unshare-confirm"),
        )
        DeviceSharing.Confirm.OptIn -> PromptAlert(
            prompt = MemberSpace.optInPrompt(),
            onDismiss = { pending = null },
            handlers = mapOf(MemberSpace.ACTION_ALLOW to ::answer),
            testTags = mapOf(MemberSpace.ACTION_ALLOW to "member-space-allow"),
        )
        null -> Unit
    }
}
