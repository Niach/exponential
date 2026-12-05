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
import com.exponential.app.domain.CloudDevice
import com.exponential.app.domain.SidebarMenus
import com.exponential.app.ui.chat.ChatMenuPanel
import com.exponential.app.ui.components.ChatMenuItem
import com.exponential.app.ui.components.CloudCreateCard
import com.exponential.app.ui.components.CloudDeviceSections
import com.exponential.app.ui.components.CloudStarter
import com.exponential.app.ui.components.LocalCloudDeviceSource
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.Toaster
import com.exponential.app.ui.components.SpecimenCloudDeviceSource
import com.exponential.app.ui.components.cloudMenuItems
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassCard

// #EXP-2369 (fixtures/cloud-device.json `specimen`): the Android twin of web's
// DEV-ONLY `?dev=cloud-device` (view `cloud-device`), in its order: the
// create card, the progress card, the queued card, the cloning card, the
// first-prompt card (#EXP-2372), the device page's top
// (badges, the gear menu's rows, Usage) and the hours-used-up state. Every
// piece is the REAL component fed by the seam; captions = the specimen keys.

const val CloudDeviceSpecimenTestId = "cloud-device-specimen"

private const val SPECIMEN_VERSION = "0.14.22"

/** The firstPrompt card's starter (remote = `specimen.starterRemote`). */
private val SPECIMEN_STARTER = CloudStarter(
    repositoryId = "00000000-0000-4000-8000-000000000001",
    teamId = "00000000-0000-4000-8000-000000000002",
    remote = CloudDevice.Specimen.starterRemote,
    machineId = "specimen-cloud",
)

/** [part]: `cards` = sg_cloud-device (create, progress, queued, cloning, firstPrompt), `page` =
 *  sg_cloud-device-page (the page top + the limit), null = both (the JVM shot). */
@Composable
fun CloudDeviceSpecimenScreen(part: String? = null) {
    val cards = part == null || part == "cards"
    val page = part == null || part == "page"
    val s = CloudDevice.Specimen
    val source = remember {
        SpecimenCloudDeviceSource(s.create, mapOf("page" to s.page, "limit" to s.limit))
    }
    // The walks mount specimens outside AppNavHost: a toaster of its own for
    // the seam's failed actions.
    val toaster = remember { Toaster() }
    CompositionLocalProvider(LocalCloudDeviceSource provides source, LocalToaster provides toaster) {
        AppBackground {
            Column(
                Modifier
                    .fillMaxSize()
                    .statusBarsPadding()
                    .verticalScroll(rememberScrollState())
                    .padding(vertical = 12.dp)
                    .testTag(CloudDeviceSpecimenTestId),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (cards) {
                Caption("create")
                CloudCreateCard(source.mine(), Modifier.padding(horizontal = 16.dp).glassCard().padding(12.dp))
                Caption("progress")
                CloudCreateCard(s.progress, Modifier.padding(horizontal = 16.dp).glassCard().padding(12.dp))
                Caption("queued")
                CloudCreateCard(s.queued, Modifier.padding(horizontal = 16.dp).glassCard().padding(12.dp))
                // #EXP-2372: running on Repository, then the first prompt.
                Caption("cloning")
                CloudCreateCard(s.cloning, Modifier.padding(horizontal = 16.dp).glassCard().padding(12.dp))
                Caption("firstPrompt")
                CloudCreateCard(s.firstPrompt, Modifier.padding(horizontal = 16.dp).glassCard().padding(12.dp), starter = SPECIMEN_STARTER, onFirstPrompt = {})
                }
                if (page) {
                Caption("page")
                Title()
                CloudDeviceSections(s.page, SPECIMEN_VERSION)
                // The gear's menu, its rows shown: `menuItems` then Device settings.
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).glassCard().padding(vertical = 4.dp).testTag("cloud-device-menu")) {
                    ChatMenuPanel(
                        groups = listOf(
                            cloudMenuItems(s.page, onAct = {}, onConfirm = {}),
                            listOf(
                                ChatMenuItem(
                                    label = SidebarMenus.COPY.getValue("settings"),
                                    icon = ExpIcons.byConcept(SidebarMenus.ICONS.getValue("settings")) ?: ExpIcons.uiMore,
                                    onClick = {},
                                ),
                            ),
                        ),
                        page = null,
                        onPush = {},
                        onBack = {},
                        onPick = {},
                    )
                }
                Caption("limit")
                Title()
                CloudDeviceSections(s.limit, SPECIMEN_VERSION)
                // AT A SESSION (`sessionAlert`): the same Alert in the slot
                // over a session's composer (Use own account inert here).
                Caption("session")
                com.exponential.app.ui.session.CloudSessionLimitAlert(s.limit, onOwnAccount = {}, modifier = Modifier.padding(horizontal = 12.dp))
                }
            }
        }
    }
}

/** The page's title (`copy.title`), as its header draws it. */
@Composable
private fun Title() {
    Text(
        CloudDevice.Copy.TITLE,
        style = MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.SemiBold),
        color = MaterialTheme.colorScheme.onSurface,
        modifier = Modifier.padding(horizontal = 16.dp),
    )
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
