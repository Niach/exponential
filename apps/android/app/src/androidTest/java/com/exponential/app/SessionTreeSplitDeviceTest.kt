package com.exponential.app

import android.graphics.Bitmap
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.domain.Chats
import com.exponential.app.domain.SessionScreen
import com.exponential.app.domain.SessionTree
import dagger.hilt.android.EntryPointAccessors
import java.io.File
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.RuleChain

/**
 * #EXP-2744 on a device against a seeded stack (`seed:screenshots`, the
 * `-e instanceUrl` the suites use), in three steps (run them in order, the
 * first on a FRESH install, `pm clear`):
 * 1. [coldLoadHoldsNoEndedChild]: a cold install syncs the session ROOTS and
 *    the LIVE children; the ended child is not here.
 * 2. by hand: `am start -d exponential://session/<ENDED_CHILD>` (a push tap's
 *    link, outside the test harness): its row loads by id, its view opens.
 * 3. [chatTreeListsEveryChild]: the chat's Sessions tab lists the whole tree,
 *    the ended child too.
 * With `-e proofShots true` step 3's screen lands in `/data/local/tmp/session-tree-chat.png`.
 */
class SessionTreeSplitDeviceTest {
    private companion object {
        // apps/web/scripts/seed-screenshots.ts: the cold-start chat and its children.
        const val CHAT = "5d7a2c90-3e41-4b8f-9c16-8a2e4f0b7d13"
        const val CHAT_TITLE = "Reduce cold start below 800 ms"
        const val LIVE_CHILD = "7c1f0a52-6f3c-4e19-9a2b-2d5d0f7c8e41"
        const val ENDED_CHILD = "2b8e6f1c-4d7a-4e3b-9c5f-1a6d8e2f7b40"
        const val ENDED_TITLE = "Measure on the Galaxy A54"
        const val SYNC_MS = 90_000L
    }

    private val compose = createAndroidComposeRule<MainActivity>()

    @get:Rule
    val rules: RuleChain = RuleChain
        .outerRule(ScreenshotSessionRule(email = "demo@exponential.at", password = "screenshots-demo"))
        .around(compose)

    private fun sessions() = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext.let { context ->
        val hooks = EntryPointAccessors.fromApplication(context, ScreenshotSessionEntryPoint::class.java)
        hooks.databaseHolder().database(hooks.authRepository().defaultAccountId.value!!).sessionDao()
    }

    @Test
    fun coldLoadHoldsNoEndedChild() = runBlocking {
        val sessions = sessions()
        withTimeout(SYNC_MS) { while (sessions.getById(CHAT) == null || sessions.getById(LIVE_CHILD) == null) delay(200) }
        assertNull("an ended child is not part of the cold load", sessions.getById(ENDED_CHILD))
    }

    @Test
    fun chatTreeListsEveryChild() {
        compose.waitUntil(SYNC_MS) { compose.onAllNodes(hasTestTag(SessionTree.ListCopy.TEST_ID_LIST)).fetchSemanticsNodes().isNotEmpty() || compose.onAllNodes(hasTestTag("tab-chats")).fetchSemanticsNodes().isNotEmpty() }
        compose.onAllNodes(hasTestTag("tab-chats")).onFirst().performClick()
        compose.waitUntil(SYNC_MS) { compose.onAllNodes(hasTestTag(SessionTree.ListCopy.TEST_ID_LIST)).fetchSemanticsNodes().isNotEmpty() }
        val row = hasTestTag(Chats.TestIds.CHAT_ROW) and hasText(CHAT_TITLE, substring = true)
        compose.onNode(hasTestTag(SessionTree.ListCopy.TEST_ID_LIST)).performScrollToNode(row)
        compose.waitForIdle()
        compose.onAllNodes(row).onFirst().performClick()
        val tab = genUiTab(SessionScreen.TestIds.TABS, SessionScreen.Tab.Sessions.label)
        compose.waitUntil(SYNC_MS) { compose.onAllNodes(tab).fetchSemanticsNodes().isNotEmpty() }
        compose.onAllNodes(tab).onFirst().performClick()
        val endedRow = hasTestTag("${SessionScreen.TestIds.SESSIONS}-row") and hasText(ENDED_TITLE, substring = true)
        compose.waitUntil(SYNC_MS) { compose.onAllNodes(endedRow).fetchSemanticsNodes().isNotEmpty() }
        assertNotNull(runBlocking { sessions().getById(ENDED_CHILD) })
        proof("session-tree-chat")
    }

    private fun proof(name: String) {
        compose.waitForIdle()
        if (InstrumentationRegistry.getArguments().getString("proofShots") != "true") return
        Thread.sleep(2_000)
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        val bitmap = automation.takeScreenshot() ?: return
        val dir = File(InstrumentationRegistry.getInstrumentation().targetContext.filesDir, "session-tree-proof").apply { mkdirs() }
        File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        val shell = automation.executeShellCommand("screencap -p /data/local/tmp/$name.png")
        android.os.ParcelFileDescriptor.AutoCloseInputStream(shell).use { it.readBytes() }
    }
}
