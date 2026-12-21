package com.exponential.app.ui.session

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.domain.DeviceSandbox
import com.exponential.app.domain.DeviceSharing
import com.exponential.app.domain.MemberSpace
import com.exponential.app.domain.Prompts
import com.exponential.app.ui.components.GenUiSelect
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.components.OptionGroup
import com.exponential.app.ui.components.PromptAlert
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.settingsRowShown
import com.exponential.app.ui.theme.TextEmphasis

// #EXP-2305 (device-sharing.json): THE Teams section of a device's settings
// (web `components/devices/device-teams.tsx`): Sessions, CI and Members'
// Assistants, each a settings row whose trailing control is ONE multiple
// genUI Select, asking the fixture's confirms (removal first) before the
// write. Rendered off the synced row (no optimistic state).

private data class PendingTeams(
    val row: DeviceSharing.Row,
    val prev: List<String>,
    val next: List<String>,
    val asks: List<DeviceSharing.Confirm>,
)

private const val ACTION_UNSHARE = "unshare"

@Composable
fun DeviceTeamsSection(
    device: SteerDevice,
    teamRows: List<TeamEntity>,
    busy: Boolean,
    onWrite: (row: DeviceSharing.Row, prev: List<String>, next: List<String>) -> Unit,
    modifier: Modifier = Modifier,
) {
    val teams = remember(teamRows) { teamRows.map { DeviceSharing.Team(it.id, it.name, it.iconUrl) } }
    val section = DeviceSharing.section(device.isMine, teams.size)
    if (section == DeviceSharing.Section.Hidden) return
    var pending by remember(device.rowId) { mutableStateOf<PendingTeams?>(null) }
    // A cancel anywhere leaves the set as it was: the pickers remount off the row.
    var epoch by remember { mutableIntStateOf(0) }
    fun cancel() {
        pending = null
        epoch++
    }

    val sets = mapOf(
        DeviceSharing.Row.Sessions to device.sharedTeamIds,
        DeviceSharing.Row.Ci to device.runnerTeamIds,
        DeviceSharing.Row.Assistants to device.assistantTeamIds,
    )
    val optIn = MemberSpace.optInRow(checked = false, kind = device.kind, doctor = device.doctor)
    val rows = DeviceSharing.rows(
        kind = device.kind,
        platform = device.platform,
        sharedTeamIds = device.sharedTeamIds,
        runnerTeamIds = device.runnerTeamIds,
        assistantsDisabled = if (optIn.disabled) optIn.detail.orEmpty() else null,
        teamIds = teams.map { it.id },
    )

    fun change(row: DeviceSharing.Row, options: List<DeviceSharing.Team>, raw: String) {
        val prev = sets.getValue(row)
        val next = DeviceSharing.change(options, raw)
        if (next.toSet() == prev.toSet()) return
        val asks = DeviceSharing.confirms(row, prev, next, device.sharedTeamIds, device.sandbox, teams)
        if (asks.isEmpty()) onWrite(row, prev, next) else pending = PendingTeams(row, prev, next, asks)
    }

    // One confirm at a time (removal first); the last one writes.
    fun answer() {
        val p = pending ?: return
        val rest = p.asks.drop(1)
        if (rest.isNotEmpty()) {
            pending = p.copy(asks = rest)
        } else {
            pending = null
            onWrite(p.row, p.prev, p.next)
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
                    key(row.id, epoch) {
                        val (label, enabledDescription) = DeviceSharing.rowCopy(row.id)
                        val description = row.description ?: enabledDescription
                        if (!settingsRowShown(label, description)) return@forEachIndexed
                        if (index > 0) GroupDivider()
                        val options = row.options?.let { ids -> teams.filter { it.id in ids } } ?: teams
                        val props = DeviceSharing.selectProps(row.id, teams, sets.getValue(row.id), row.options, row.disabled)
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 16.dp, vertical = 12.dp)
                                .testTag(DeviceSharing.TestIds.row(row.id)),
                        ) {
                            Column(Modifier.weight(1f).padding(end = 12.dp)) {
                                Text(
                                    label,
                                    style = MaterialTheme.typography.bodyLarge,
                                    color = MaterialTheme.colorScheme.onSurface.copy(
                                        alpha = if (row.disabled) TextEmphasis.Quaternary else TextEmphasis.Primary,
                                    ),
                                )
                                Text(
                                    description,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurface.copy(
                                        alpha = if (row.disabled) TextEmphasis.Quaternary else TextEmphasis.Secondary,
                                    ),
                                )
                            }
                            Box(Modifier.widthIn(max = 160.dp)) {
                                GenUiSelect(
                                    surfaceId = "device-teams-${row.id.wire}",
                                    props = props,
                                    onChange = { raw -> change(row.id, options, raw) },
                                    enabled = !row.disabled && !busy,
                                    node = row.id.wire,
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    when (val ask = pending?.asks?.firstOrNull()) {
        is DeviceSharing.Confirm.Unshare -> PromptAlert(
            prompt = Prompts.UnshareDevice.prompt(ask.team),
            onDismiss = { cancel() },
            handlers = mapOf(ACTION_UNSHARE to { answer() }),
            testTags = mapOf(ACTION_UNSHARE to "device-teams-unshare-confirm"),
        )
        is DeviceSharing.Confirm.Share -> PromptAlert(
            prompt = DeviceSandbox.sharePrompt(ask.team),
            onDismiss = { cancel() },
            handlers = mapOf(DeviceSandbox.ACTION_SHARE to { answer() }),
            testTags = mapOf(DeviceSandbox.ACTION_SHARE to "device-sandbox-share-confirm"),
        )
        DeviceSharing.Confirm.OptIn -> PromptAlert(
            prompt = MemberSpace.optInPrompt(),
            onDismiss = { cancel() },
            handlers = mapOf(MemberSpace.ACTION_ALLOW to { answer() }),
            testTags = mapOf(MemberSpace.ACTION_ALLOW to "member-space-allow"),
        )
        null -> Unit
    }
}
