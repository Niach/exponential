package com.exponential.app.ui.styleguide

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.DeviceSandbox
import com.exponential.app.ui.components.DeviceSandboxBadge
import com.exponential.app.ui.components.SandboxSessionChip
import com.exponential.app.ui.session.DeviceSandboxGroup
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassGroup

// #EXP-2231 (fixtures/device-sandbox.json): the Android twin of web's DEV-ONLY
// `?dev=device-sandbox` (view `device-sandbox`), state for state: the Sandbox
// group on with its hosts, a refused host, unavailable, full access, a team
// owner's on-only switch and a member's, the three badges and the session
// header's chip. Captions = the fixture's case names.

const val DeviceSandboxSpecimenTestId = "device-sandbox-specimen"

private val SPECIMEN_HOSTS = listOf("registry.lan:5000", "192.168.1.20:5432")

private fun badgeOf(shared: Boolean, sandbox: Boolean, available: Boolean) =
    DeviceSandbox.sandboxBadge(shared, sandbox, available)

@Composable
fun DeviceSandboxSpecimenScreen() {
    var checked by remember { mutableStateOf(true) }
    var hosts by remember { mutableStateOf(SPECIMEN_HOSTS) }
    AppBackground {
        Column(
            Modifier
                .fillMaxSize()
                .statusBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(vertical = 12.dp)
                .testTag(DeviceSandboxSpecimenTestId),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Caption("shared, sandboxed")
            DeviceSandboxGroup(
                checked = checked,
                owner = true,
                badge = badgeOf(true, checked, true),
                hosts = hosts,
                onToggle = { checked = it },
                onHosts = { hosts = it },
            )
            Caption("no port")
            DeviceSandboxGroup(checked = true, owner = true, badge = badgeOf(true, true, true), hosts = emptyList(), hostsRefused = true, onToggle = {}, onHosts = {})
            Caption("shared, sandbox on but unavailable")
            DeviceSandboxGroup(checked = true, owner = true, badge = badgeOf(true, true, false), hosts = emptyList(), onToggle = {}, onHosts = {})
            Caption("shared, full access")
            DeviceSandboxGroup(checked = false, owner = true, badge = badgeOf(true, false, true), hosts = emptyList(), onToggle = {}, onHosts = {})
            Caption("a team owner turns it on")
            DeviceSandboxGroup(checked = false, owner = false, teamOwner = true, badge = badgeOf(true, false, true), hosts = emptyList(), onToggle = {}, onHosts = {})
            Caption("a member never changes it")
            DeviceSandboxGroup(checked = true, owner = false, badge = badgeOf(true, true, true), hosts = emptyList(), onToggle = {}, onHosts = {})
            Caption("shared, sandboxed · shared, full access · shared, sandbox on but unavailable")
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp).glassGroup().padding(horizontal = 16.dp, vertical = 12.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                DeviceSandboxBadge(badgeOf(true, true, true))
                DeviceSandboxBadge(badgeOf(true, false, true))
                DeviceSandboxBadge(badgeOf(true, true, false))
            }
            Caption("a teammate's tree on a sandboxed device")
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp).glassGroup().padding(horizontal = 16.dp, vertical = 12.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "Sort today's widget reports",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                SandboxSessionChip("Acme build server")
            }
        }
    }
}

@Composable
private fun Caption(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        modifier = Modifier.padding(start = 20.dp, end = 20.dp, top = 6.dp),
    )
}
