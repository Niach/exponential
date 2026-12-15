package com.exponential.app

import android.content.Context
import android.graphics.Bitmap
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.domain.SidebarMenus
import com.exponential.app.ui.components.LocalOverlayToaster
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.ToastHost
import com.exponential.app.ui.components.Toaster
import com.exponential.app.ui.teams.TEAMS_DESIGN_SYSTEM_SPECIMEN_TEST_ID
import com.exponential.app.ui.teams.TeamsDesignSystemSpecimenMenu
import com.exponential.app.ui.teams.TeamsDesignSystemSpecimenScreen
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import org.junit.Rule
import org.junit.Test

/**
 * #EXP-2773 on a device, no backend: the Teams tab's design system rows, a
 * design system row's menu (Open, Edit, Copy link, Move to folder) and a
 * member's New list (Chat, Design system). With `-e proofShots true` each
 * screen lands in the app's `files/design-system-nav-proof/`.
 */
class DesignSystemNavDeviceTest {
    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    private val context: Context get() = InstrumentationRegistry.getInstrumentation().targetContext

    private fun shot(name: String) {
        if (InstrumentationRegistry.getArguments().getString("proofShots") != "true") return
        compose.waitForIdle()
        Thread.sleep(800)
        val bitmap = InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot() ?: return
        val dir = File(context.filesDir, "design-system-nav-proof").apply { mkdirs() }
        File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun show(content: @androidx.compose.runtime.Composable () -> Unit) {
        compose.runOnUiThread {
            compose.activity.setContent {
                ExponentialTheme {
                    val toaster = remember { Toaster() }
                    CompositionLocalProvider(
                        LocalContentColor provides MaterialTheme.colorScheme.onBackground,
                        LocalToaster provides toaster,
                        LocalOverlayToaster provides toaster,
                    ) {
                        AppBackground {
                            Box(Modifier.fillMaxSize()) {
                                content()
                                ToastHost(toaster)
                            }
                        }
                    }
                }
            }
        }
        compose.waitForIdle()
    }

    @Test
    fun teamsTabDesignSystemRowsAndMenus() {
        show { TeamsDesignSystemSpecimenScreen() }
        compose.onNodeWithTag(TEAMS_DESIGN_SYSTEM_SPECIMEN_TEST_ID).assertExists()
        compose.onNode(hasText("Acme Brand")).assertExists()
        compose.onNode(hasText("Zinc")).assertExists()
        shot("android-teams-design-systems")
        show { TeamsDesignSystemSpecimenScreen(TeamsDesignSystemSpecimenMenu.Row) }
        compose.onNode(hasTestTag("team-menu-edit"), useUnmergedTree = true).assertExists()
        compose.onNode(hasText(SidebarMenus.COPY.getValue("copy-link")), useUnmergedTree = true).assertExists()
        shot("android-design-system-menu")
        show { TeamsDesignSystemSpecimenScreen(TeamsDesignSystemSpecimenMenu.New) }
        compose.onNode(hasTestTag("team-menu-new-design-system"), useUnmergedTree = true).assertExists()
        shot("android-team-new-design-system")
    }
}
