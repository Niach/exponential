package com.exponential.app

import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.exponential.app.domain.Chats
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain
import org.junit.runner.RunWith

// TEMP (#EXP-2305 pictures, never committed): the device settings' Teams
// section and its Sessions picker sheet.
@RunWith(AndroidJUnit4::class)
class ZzTmpDeviceTeamsShot {
    private val permissionRule = ScreenshotFlow.permissionRule()
    private val composeRule = createAndroidComposeRule<MainActivity>()
    private val sessionRule = ScreenshotSessionRule(ScreenshotFlow.DEMO_EMAIL, ScreenshotFlow.DEMO_PASSWORD)

    @get:Rule
    val rules: RuleChain = RuleChain.outerRule(permissionRule).around(sessionRule).around(composeRule)

    private val flow by lazy { ScreenshotFlow(composeRule) }

    @Test
    fun shots() {
        val row = hasTestTag("${Chats.TestIds.MORE_MENU_ROW}-devices")
        flow.waitFor(hasTestTag(Chats.TestIds.TAB_MORE), ScreenshotFlow.FIRST_SYNC_TIMEOUT)
        composeRule.onNode(hasTestTag(Chats.TestIds.TAB_MORE)).performClick()
        flow.waitFor(row, ScreenshotFlow.NAV_TIMEOUT)
        composeRule.onNode(row).performClick()
        flow.waitFor(hasText("Studio workstation", substring = true), ScreenshotFlow.SYNC_TIMEOUT)
        composeRule.onAllNodes(hasTestTag("device-actions")).onFirst().performClick()
        flow.waitFor(hasTestTag("device-settings-button"), ScreenshotFlow.NAV_TIMEOUT)
        composeRule.onNode(hasTestTag("device-settings-button")).performClick()
        flow.waitFor(hasTestTag("device-teams-sessions-pill"), ScreenshotFlow.NAV_TIMEOUT)
        flow.settle(longer = true)
        flow.screenshot("tmp_device-teams")
        composeRule.onNode(hasTestTag("device-teams-sessions-pill")).performClick()
        flow.waitFor(hasTestTag("scope-shortcut-none"), ScreenshotFlow.NAV_TIMEOUT)
        flow.settle(longer = true)
        flow.screenshot("tmp_device-teams-picker")
    }
}
