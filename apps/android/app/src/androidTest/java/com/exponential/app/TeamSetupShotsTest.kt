package com.exponential.app

import android.graphics.Bitmap
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.runner.RunWith
import java.io.File

// EXP-2349 scratch capture (never committed): the team setup board and devices steps.
@RunWith(AndroidJUnit4::class)
class TeamSetupShotsTest {
    private val composeRule = createAndroidComposeRule<MainActivity>()
    private val sessionRule = ScreenshotSessionRule(email = ScreenshotFlow.STARTER_EMAIL, password = ScreenshotFlow.STARTER_PASSWORD)

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(ScreenshotFlow.permissionRule()).around(sessionRule).around(composeRule)

    private val flow by lazy { ScreenshotFlow(composeRule) }

    private fun shot(name: String) {
        flow.pump()
        Thread.sleep(1500)
        val bmp = InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot()
        val dir = File(InstrumentationRegistry.getInstrumentation().targetContext.filesDir, "exp2349").apply { mkdirs() }
        File(dir, "$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    @Test
    fun capture() {
        val tag = InstrumentationRegistry.getArguments().getString("tag") ?: "x"
        flow.waitFor(hasTestTag("onboarding-board-step"), ScreenshotFlow.FIRST_SYNC_TIMEOUT)
        flow.settle()
        composeRule.waitForIdle()
        shot("android-board-$tag")
        composeRule.onNodeWithTag("team-setup-skip").performClick()
        flow.waitFor(hasTestTag("onboarding-invite-step"), ScreenshotFlow.NAV_TIMEOUT)
        composeRule.onNodeWithTag("team-setup-skip").performClick()
        flow.waitFor(hasTestTag("onboarding-devices-step"), ScreenshotFlow.NAV_TIMEOUT)
        flow.waitFor(hasTestTag("team-setup-device-shots-build-01"), ScreenshotFlow.SYNC_TIMEOUT)
        composeRule.onNodeWithTag("team-setup-device-shots-build-01").performClick()
        composeRule.onNodeWithTag("team-setup-device-shots-mac-02").performClick()
        flow.settle()
        shot("android-devices-$tag")
    }
}
