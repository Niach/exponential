package com.exponential.app

import android.content.Context
import android.graphics.Bitmap
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.domain.IssueSearch
import com.exponential.app.ui.agent.AgentIssueInsertPage
import com.exponential.app.ui.agent.AgentIssuePickerPage
import com.exponential.app.ui.agent.IssueOption
import com.exponential.app.ui.agent.NewComposerContextPage
import com.exponential.app.ui.issue.DuplicatePickerSheet
import com.exponential.app.ui.issue.RelationPickerSheet
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

/**
 * #EXP-2608: the issue pickers over one team's 1,000 issues, no backend.
 * Each opens with its rows on the FIRST frame (the sheet never opens empty)
 * and, after a query, lists the engine's top row ([IssueSearch.rank]); the
 * Implement picker pins its checked rows on a query change (EXP-241). With
 * `-e proofShots true` each state lands in the app's `files/picker-proof/`.
 */
class IssuePickerRankDeviceTest {
    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    private val context: Context get() = InstrumentationRegistry.getInstrumentation().targetContext

    private val entities = (1..POOL).map { n ->
        IssueEntity(
            id = "i$n", boardId = "b", number = n, identifier = "MOB-$n",
            title = "${WORDS[n % WORDS.size]} ${WORDS[(n / 7) % WORDS.size]} in ${AREAS[n % AREAS.size]} #$n",
            description = "Seen on build $n.", status = STATUSES[n % STATUSES.size], priority = "none",
            sortOrder = n.toDouble(), createdAt = stamp(n), updatedAt = stamp(n),
        )
    }
    private val options = entities.map {
        IssueOption(
            id = it.id, identifier = it.identifier, title = it.title, repositoryId = null, status = it.status,
            priority = null, description = it.description, createdAt = it.createdAt, updatedAt = it.updatedAt,
            resolvedStatus = null,
        )
    }

    private fun shot(name: String) {
        if (InstrumentationRegistry.getArguments().getString("proofShots") != "true") return
        compose.waitForIdle()
        Thread.sleep(800)
        val bitmap = InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot() ?: return
        val dir = File(context.filesDir, "picker-proof").apply { mkdirs() }
        File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun show(content: @Composable () -> Unit) {
        compose.runOnUiThread {
            compose.activity.setContent {
                ExponentialTheme {
                    CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground) {
                        Box(Modifier.fillMaxSize().statusBarsPadding()) { content() }
                    }
                }
            }
        }
        compose.waitForIdle()
    }

    private fun has(text: String) =
        compose.onAllNodes(hasText(text, substring = true), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    private fun waitFor(text: String) = compose.waitUntil(15_000) { has(text) }

    /** The first frame already lists the newest issue: no empty sheet. */
    private fun assertFirstFrame() = assertTrue("the picker opened empty", has(entities.last().title))

    private fun type(query: String) {
        compose.onAllNodes(hasSetTextAction(), useUnmergedTree = true)[0].performTextInput(query)
    }

    private fun top(pool: List<IssueSearch.Row>, query: String, exclude: Set<String> = emptySet()) =
        IssueSearch.rank(pool, query, exclude = exclude).first().title

    @Test
    fun theDuplicatePickerRanksOneThousandIssues() {
        show { DuplicatePickerSheet(candidates = entities, onPick = {}, onDismiss = {}) }
        waitFor(entities.last().title)
        assertFirstFrame()
        shot("duplicate-open")
        type(QUERY)
        waitFor(top(entities, QUERY))
        shot("duplicate-query")
    }

    @Test
    fun theRelationPickerRanksOneThousandIssues() {
        show { RelationPickerSheet(candidates = entities, onPick = { _, _ -> }, onDismiss = {}) }
        waitFor("Blocked by")
        compose.onAllNodes(hasText("Blocked by"), useUnmergedTree = true)[0].performClick()
        waitFor(entities.last().title)
        assertFirstFrame()
        shot("relation-open")
        type(QUERY)
        waitFor(top(entities, QUERY))
        shot("relation-query")
    }

    @Test
    fun theInsertPageRanksOneThousandIssues() {
        show { AgentIssueInsertPage(issues = options, onPick = {}) }
        assertFirstFrame()
        shot("insert-open")
        type(QUERY)
        waitFor(top(options, QUERY))
        shot("insert-query")
    }

    @Test
    fun theImplementPagePinsItsChecksOnAQueryChange() {
        show {
            var checked by remember { mutableStateOf(setOf<String>()) }
            AgentIssuePickerPage(
                issues = options,
                checkedIds = checked,
                onToggle = { id -> checked = if (id in checked) checked - id else checked + id },
                onDone = {},
            )
        }
        assertFirstFrame()
        shot("implement-open")
        val picked = entities.last()
        compose.onAllNodes(hasText(picked.title), useUnmergedTree = true)[0].performClick()
        type(QUERY)
        // EXP-241: the checked row is pinned above the ranked rows, the
        // query's best match follows it.
        waitFor(top(options, QUERY, exclude = setOf(picked.id)))
        assertTrue(has(picked.title))
        shot("implement-query")
    }

    @Test
    fun theContextPageRanksOneThousandIssues() {
        show { NewComposerContextPage(issues = options, text = "Look at #${entities.last().identifier} ", onToggle = { _, _ -> }) }
        assertFirstFrame()
        shot("context-open")
        type(QUERY)
        waitFor(top(options, QUERY))
        shot("context-query")
    }

    private companion object {
        const val POOL = 1_000
        const val QUERY = "sync"
        val WORDS = listOf("Sync", "Crash", "Draft", "Badge", "Upload", "Login", "Scroll", "Widget", "Theme", "Search", "Share")
        val AREAS = listOf("the inbox", "the board", "settings", "the composer", "the widget", "search")
        val STATUSES = listOf("backlog", "in_progress", "in_review", "done", "backlog")

        /** Hourly from 2026-01-01: the higher the number, the newer the issue. */
        fun stamp(n: Int): String = java.time.Instant.parse("2026-01-01T00:00:00Z").plusSeconds(n * 3_600L).toString()
    }
}
