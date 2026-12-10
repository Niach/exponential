package com.exponential.app.ui.components

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.unit.toSize
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.test.swipeUp
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.MainActivity
import com.exponential.app.domain.Dock
import com.exponential.app.domain.Waits
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.session.SessionWaits
import com.exponential.app.ui.session.WaitsSheet
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.theme.ExponentialTheme
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Rule
import org.junit.Test

/**
 * #EXP-2697: every Android bottom sheet that holds a scrollable list (THE
 * GlassSheet: the "Waiting on" Dock sheet, pickers, custom sheets; genUI's
 * Drawer layer: the Select sheet, the Menu action sheet, a Drawer). A swipe
 * or a fling inside the list scrolls the list and never drags, stretches or
 * dismisses the sheet, and the sheet always comes to rest (before the fix a
 * fling at the list's end bounced the sheet into a loop that pushed it under
 * the status bar and never settled). With `-e slow true` every gesture is
 * slowed down for a screen recording.
 */
class SheetScrollDeviceTest {
    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    private val slow get() = InstrumentationRegistry.getArguments().getString("slow") == "true"
    private val swipeMs get() = if (slow) 700L else 250L

    /** Waits for the sheet to come to rest: a sheet that never settles is the bug. */
    private fun settle(what: String) {
        try {
            compose.waitForIdle()
        } catch (e: Throwable) {
            if (e::class.simpleName != "ComposeNotIdleException") throw e
            fail("the sheet never came to rest after $what")
        }
        if (slow) Thread.sleep(1200)
    }

    private fun mount(content: @Composable () -> Unit) {
        compose.runOnUiThread {
            compose.activity.setContent {
                ExponentialTheme {
                    CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground) {
                        AppBackground { Box(Modifier.fillMaxSize()) { content() } }
                    }
                }
            }
        }
        compose.waitForIdle()
    }

    /** The M3 bottom sheet's surface (its pane title), whichever shell opened it. */
    private fun sheet() = compose.onNode(SemanticsMatcher.keyIsDefined(SemanticsProperties.PaneTitle), useUnmergedTree = true)

    /** Unclipped: a sheet slid off the window keeps its real position. */
    private fun bounds(node: SemanticsNodeInteraction): Rect = node.fetchSemanticsNode().let { Rect(it.positionInWindow, it.size.toSize()) }

    private fun waitForText(text: String) = compose.waitUntil(10_000) {
        compose.onAllNodes(hasText(text), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
    }

    /**
     * The shared check. Swipes start inside the list (the sheet's middle, never
     * its handle or a pinned footer); [first] = the list's first row.
     */
    private fun assertListScrollsNotTheSheet(first: String) {
        settle("opening")
        val rest = bounds(sheet())
        val firstNode = { compose.onAllNodes(hasText(first), useUnmergedTree = true)[0] }
        val startTop = bounds(firstNode()).top
        fun up(ms: Long) = sheet().performTouchInput {
            swipeUp(startY = centerY + height * 0.15f, endY = top + height * 0.05f, durationMillis = ms)
        }
        repeat(3) {
            up(swipeMs)
            settle("swipe ${it + 1}")
            assertEquals("the sheet moved while its list scrolled (swipe ${it + 1})", rest.top, bounds(sheet()).top, 2f)
        }
        val scrolledTop = runCatching { bounds(firstNode()).top }.getOrNull()
        assertTrue("the list never scrolled (first row $startTop → $scrolledTop)", scrolledTop == null || scrolledTop < startTop - 40f)
        // Flings at (and past) the list's end: the sheet neither bounces nor locks up.
        repeat(2) {
            up(60)
            settle("a fling up")
            assertEquals("a fling up moved the sheet", rest.top, bounds(sheet()).top, 2f)
        }
        // A fling down on the scrolled list scrolls it back; reaching the top never dismisses the sheet.
        sheet().performTouchInput { swipeDown(startY = centerY - height * 0.15f, endY = centerY + height * 0.15f, durationMillis = 60) }
        settle("a fling down")
        assertTrue("a fling down on the list dismissed the sheet", sheetShown())
        assertEquals("a fling down moved the sheet", rest.top, bounds(sheet()).top, 2f)
        // The handle still drags the sheet away.
        sheet().performTouchInput { swipeDown(startY = top + 12f, endY = top + height * 0.9f, durationMillis = swipeMs) }
        settle("a drag on the handle")
        assertTrue("the handle no longer drags the sheet", !sheetShown() || bounds(sheet()).top > rest.top + 100f)
    }

    private fun sheetShown() = compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.PaneTitle), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    /** THE "Waiting on" sheet (Danny's report): DockSheet + the waits surface, folded (> 20 watches). */
    @Test
    fun waitingOnSheet() {
        val now = 1_765_000_000_000L
        val sessions = (1..14).map { Waits.SessionSubject("s$it", "Child session number $it", "EXP-${100 + it}", if (it % 3 == 0) "needs_input" else "working", null) }
        val prs = (1..12).map { Waits.PullRequestSubject("p$it", 40 + it, "Pull request number $it", "open", if (it % 2 == 0) "running" else "pending") }
        val issues = (1..12).map { Waits.IssueSubject("i$it", "EXP-${300 + it}", "Issue number $it", "In Review", "in_review") }
        val watches = sessions.map { Waits.Watch("w-${it.id}", "session", it.id, it.title) } +
            prs.map { Waits.Watch("w-${it.id}", "pr_checks", it.id, it.title) } +
            issues.map { Waits.Watch("w-${it.id}", "issue_status", it.id, it.title, status = "done") }
        // Every section expanded: a list a few screens long.
        val view = Waits.waitsView(Waits.Input(watches, sessions, prs, issues, expanded = listOf("sessions", "pullRequests", "issues"), now = now))!!
        val open = view.sections.associate { it.kind to true }
        val waits = SessionWaits(emptyList(), view, "", now, open) { _, _, _, _ -> }
        val row = Dock.Row("watches", Dock.Kind.Watches, Dock.Tint.Muted, "ui-clock", "Waiting on", null, null, "", true, null)
        mount {
            DockSheet(row = row, onDismiss = {}) { scope -> WaitsSheet(waits, scope, surfaceId = "waits-test") }
        }
        val first = view.sections.first().rows.first().title!!
        waitForText(first)
        assertListScrollsNotTheSheet(first)
    }

    /** A picker / custom sheet: THE GlassSheet holding a LazyColumn. */
    @Test
    fun glassSheetList() {
        mount {
            GlassSheet(title = "Pick one", onDismiss = {}) {
                LazyColumn {
                    items((1..60).toList()) { GlassSheetRow(label = "Row $it", onClick = {}) }
                }
            }
        }
        waitForText("Row 1")
        assertListScrollsNotTheSheet("Row 1")
    }

    private fun json(s: String): JsonObject = Json.parseToJsonElement(s).jsonObject

    /** genUI's Select on a phone: the core's bottom sheet (a Drawer layer). */
    @Test
    fun coreSelectSheet() {
        val options = (1..50).joinToString(",") { """{"label":"Option $it","value":"o$it"}""" }
        val tree = json(
            """{"id":"root","component":"Box","style":{"padding":16},"children":[
              {"id":"sel","component":"Select","props":{"label":"Board","name":"board","options":[$options],"value":"o2"}}]}""",
        )
        mount { CiSurface(surfaceId = "select-test", tree = tree) }
        compose.onNodeWithText("Option 2", useUnmergedTree = true).performClick()
        waitForText("Option 1")
        assertListScrollsNotTheSheet("Option 1")
    }

    /** genUI's bottom Drawer holding a long list. */
    @Test
    fun coreDrawer() {
        val rows = (1..60).joinToString(",") { """{"id":"r$it","component":"Text","props":{"text":"Drawer row $it"}}""" }
        val tree = json(
            """{"id":"root","component":"Box","children":[
              {"id":"dr","component":"Drawer","props":{"title":"Filters","side":"bottom","open":true},"children":[$rows],
               "slots":{"trigger":{"id":"t","component":"Button","props":{"label":"Filters"}}}}]}""",
        )
        mount { CiSurface(surfaceId = "drawer-test", tree = tree) }
        waitForText("Drawer row 1")
        assertListScrollsNotTheSheet("Drawer row 1")
    }

    /** genUI's Menu on a phone: the action sheet. */
    @Test
    fun coreMenuSheet() {
        val items = (1..150).joinToString(",") { """{"label":"Action $it","value":"a$it"}""" }
        val tree = json(
            """{"id":"root","component":"Box","style":{"padding":16},"children":[
              {"id":"m","component":"Menu","props":{"label":"More","openOn":"press","items":[$items]},
               "children":[{"id":"mt","component":"Button","props":{"label":"More"}}]}]}""",
        )
        mount { CiSurface(surfaceId = "menu-test", tree = tree) }
        compose.onNodeWithText("More", useUnmergedTree = true).performClick()
        waitForText("Action 1")
        assertListScrollsNotTheSheet("Action 1")
    }
}
