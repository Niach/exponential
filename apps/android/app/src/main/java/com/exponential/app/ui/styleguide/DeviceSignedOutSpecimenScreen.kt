package com.exponential.app.ui.styleguide

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.exponential.app.data.api.AgentAccount
import com.exponential.app.data.api.AgentAccountProfile
import com.exponential.app.data.api.DeviceLatestVersions
import com.exponential.app.data.api.DeviceOwner
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.domain.AgentAccountsRows
import com.exponential.app.domain.CloudDevice
import com.exponential.app.domain.DevicesList
import com.exponential.app.ui.components.CloudDeviceBadgeLine
import com.exponential.app.ui.components.CloudResetButton
import com.exponential.app.ui.components.DeviceSignedOutAlert
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.Toaster
import com.exponential.app.ui.session.DeviceCard
import com.exponential.app.ui.session.OpenAccountMemory
import com.exponential.app.ui.theme.AppBackground

// #EXP-2873 (devices-list.json `signedOut`): the Android twin of web's
// `?dev=device-signed-out`: the top of an own device's settings by kind, then
// the cards of an own device and a teammate's.

const val DeviceSignedOutSpecimenTestId = "device-signed-out-specimen"

private const val ORIGIN = "https://app.exponential.at"

@Composable
fun DeviceSignedOutSpecimenScreen() {
    val toaster = remember { Toaster() }
    CompositionLocalProvider(LocalToaster provides toaster) {
        AppBackground {
            Column(
                Modifier
                    .fillMaxSize()
                    .statusBarsPadding()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 12.dp)
                    .testTag(DeviceSignedOutSpecimenTestId),
                verticalArrangement = Arrangement.spacedBy(24.dp),
            ) {
                Top("Build server") { DeviceSignedOutAlert("server", ORIGIN) }
                Top("Laptop") { DeviceSignedOutAlert("desktop", ORIGIN) }
                Top(CloudDevice.Copy.TITLE) {
                    val view = CloudDevice.Specimen.page
                    DeviceSignedOutAlert("cloud", ORIGIN) { CloudResetButton(view) }
                    CloudDeviceBadgeLine(view, VERSION, signedOut = true)
                }
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Card(device("Build server"))
                    Card(device("Team server", DeviceOwner(id = "other", name = "Mia Berg")))
                }
            }
        }
    }
}

@Composable
private fun Top(name: String, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(
            name,
            style = MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.SemiBold),
            color = MaterialTheme.colorScheme.onSurface,
        )
        content()
    }
}

@Composable
private fun Card(device: SteerDevice) {
    DeviceCard(
        device = device,
        latestVersions = DeviceLatestVersions(),
        commandStates = emptyMap(),
        deviceBusy = false,
        onOpenSettings = {},
        logins = remember(device) { AgentAccountsRows.deviceLoginRows(device) },
        onRemoveAccount = {},
        onSignOutAccount = {},
        onSignIn = { _, _ -> },
        onAddAccount = {},
        onUpdate = {},
        openAccount = remember { OpenAccountMemory(DevicesList.RememberedAccount.Untouched) },
    )
}

private const val VERSION = "0.14.226"

private fun device(name: String, owner: DeviceOwner? = null) = SteerDevice(
    deviceId = name,
    deviceLabel = name,
    kind = SteerDevice.KIND_SERVER,
    agents = listOf("claude"),
    acpAgents = listOf("claude"),
    online = false,
    signedOut = true,
    registered = true,
    version = VERSION,
    lastSeenAt = "2026-12-29T11:00:00Z",
    sandbox = true,
    sharedTeamIds = if (owner == null) emptyList() else listOf("team"),
    owner = owner,
    agentAccounts = mapOf(
        "claude" to AgentAccount(
            signedIn = true,
            email = "anna@example.com",
            health = "ok",
            profiles = listOf(AgentAccountProfile(id = "a", active = true, email = "anna@example.com", signedIn = true, health = "ok")),
        ),
    ),
)
