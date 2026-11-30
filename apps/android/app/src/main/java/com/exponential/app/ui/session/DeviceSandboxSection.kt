package com.exponential.app.ui.session

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.DeviceSandbox
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.ci.CiSurfaceHandle
import com.exponential.app.ui.components.DeviceSandboxBadge
import com.exponential.app.ui.components.FieldError
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.components.OptionGroup
import com.exponential.app.ui.components.SwitchRow
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

// #EXP-2231 (fixtures/device-sandbox.json, UI ×4; web
// `components/devices/device-sandbox.tsx` DeviceSandboxGroup): the Sandbox
// group of a server's Device settings, right under Sharing. THE toggle row
// (`copy.toggle`, the badge beside it only when `unavailable`, no subtitle),
// then while on the `copy.hosts` row holding THE ChipInput (genUI's, painted
// by the core catalog like the CI runner's labels).

private const val HOSTS_PATH = "/hosts"
private const val HOSTS_EVENT = "sandbox-hosts"
private const val HOSTS_ID = "device-sandbox-hosts"

/**
 * The Sandbox group as drawn. [owner] = the device's owner (the only one who
 * turns it off and edits the hosts); a team owner gets the switch only while
 * it is off. [onToggle] = the switch moved (turning off is confirmed by the
 * host); [onHosts] = the stored list changed.
 */
@Composable
fun DeviceSandboxGroup(
    checked: Boolean,
    owner: Boolean,
    badge: DeviceSandbox.Badge?,
    hosts: List<String>,
    onToggle: (Boolean) -> Unit,
    onHosts: (List<String>) -> Unit,
    teamOwner: Boolean = false,
    busy: Boolean = false,
    /** The specimen: the hosts field opens on its inline refusal. */
    hostsRefused: Boolean = false,
) {
    val mayToggle = owner || (teamOwner && !checked)
    OptionGroup {
        SwitchRow(
            title = DeviceSandbox.Copy.TOGGLE,
            checked = checked,
            onCheckedChange = onToggle,
            enabled = mayToggle && !busy,
            // The switch says on or off; the badge speaks only when the
            // sandbox cannot run here.
            titleTrailing = if (badge?.kind == DeviceSandbox.BADGE_UNAVAILABLE) {
                { DeviceSandboxBadge(badge) }
            } else {
                null
            },
            modifier = Modifier.testTag("device-settings-sandbox"),
        )
        if (checked && owner) {
            GroupDivider()
            SandboxHostsField(hosts = hosts, disabled = busy, initialRefused = hostsRefused, onChange = onHosts)
        }
    }
}

/** THE ChipInput of `copy.hosts`. The bound `values` are the stored hosts:
 *  a refused or normalised entry is rewritten in the field, and the refusal
 *  reads inline under it (`copy.hostInvalid`). */
@Composable
private fun SandboxHostsField(
    hosts: List<String>,
    disabled: Boolean,
    initialRefused: Boolean,
    onChange: (List<String>) -> Unit,
) {
    var refused by remember { mutableStateOf(initialRefused) }
    val handle = remember { CiSurfaceHandle() }
    val latestHosts by rememberUpdatedState(hosts)
    val tree = remember(disabled) {
        buildJsonObject {
            put("id", HOSTS_ID)
            put("component", "ChipInput")
            putJsonObject("props") {
                put("label", DeviceSandbox.Copy.HOSTS)
                put("name", HOSTS_ID)
                putJsonObject("values") { put("@path", HOSTS_PATH) }
                put("placeholder", DeviceSandbox.Copy.HOSTS_PLACEHOLDER)
                put("max", DeviceSandbox.MAX_HOSTS)
                put("disabled", disabled)
            }
            putJsonObject("on") {
                putJsonObject("change") { putJsonObject("event") { put("name", HOSTS_EVENT) } }
            }
        }
    }
    fun values(list: List<String>) = JsonArray(list.map(::JsonPrimitive))
    LaunchedEffect(hosts) { handle.setData(HOSTS_PATH, values(hosts)) }
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
        CiSurface(
            surfaceId = HOSTS_ID,
            tree = tree,
            modifier = Modifier.fillMaxWidth().testTag(HOSTS_ID),
            data = mapOf("hosts" to values(hosts)),
            handle = handle,
        ) { name, _, payload ->
            if (name != HOSTS_EVENT) return@CiSurface
            val entries = (payload?.get("values") as? JsonArray) ?: return@CiSurface
            val next = DeviceSandbox.hostsFrom(entries.map { (it as? JsonPrimitive)?.content ?: it.toString() })
            refused = next.refused
            handle.setData(HOSTS_PATH, values(next.hosts))
            if (next.hosts != latestHosts) onChange(next.hosts)
        }
        FieldError(
            if (refused) DeviceSandbox.Copy.HOST_INVALID else null,
            modifier = Modifier.padding(top = 4.dp).testTag("device-sandbox-hosts-error"),
        )
    }
}
