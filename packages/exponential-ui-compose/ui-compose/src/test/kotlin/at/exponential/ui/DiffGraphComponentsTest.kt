package at.exponential.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import at.exponential.ui.compose.ExponentialSurface
import at.exponential.ui.host.HostPlugin
import at.exponential.ui.host.SurfaceActionEvent
import at.exponential.ui.json.JsonValue
import at.exponential.ui.measure.FontResolver
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.SurfaceOptions
import at.exponential.ui.theme.Mode
import at.exponential.ui.theme.ThemeHandle
import com.github.takahirom.roborazzi.RoborazziOptions
import com.github.takahirom.roborazzi.RoborazziTaskType
import com.github.takahirom.roborazzi.captureRoboImage
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/**
 * #EDE-358 (docs/diff-graph-contract.md) on the Compose painter: the Diff
 * specimen (header button, rows read `added` / `removed`, the no-rows note,
 * the header press writing `open` and firing `change`) and the Graph
 * specimen (nodes as buttons named `identifier title`, the selected node, a
 * press writing `value` and firing `select`). `EXPONENTIAL_UI_CI_PNG_DIR=<dir>`
 * saves them as painted (`android-diff.png`, `android-graph.png`).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w390dp-h2400dp-xhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class DiffGraphComponentsTest {
    @get:Rule
    val compose = createComposeRule()

    @Before
    fun setUp() = Fixtures.require()

    private class Host : HostPlugin {
        val actions = ArrayList<SurfaceActionEvent>()
        override fun onAction(event: SurfaceActionEvent) {
            actions.add(event)
        }
        override fun icon(name: String, size: Float): (@Composable () -> Unit)? = CiTestIcons.icon(name)
        override fun resolveUrl(src: String): String = ""
    }

    private val density: Float get() = RuntimeEnvironment.getApplication().resources.displayMetrics.density

    private fun model(host: Host): SurfaceModel {
        val shaper = robolectricShaper(FontResolver { null }, density)
        return SurfaceModel("dg", SurfaceOptions(theme = ThemeHandle.builtin("exponential"), mode = Mode.Dark), host, CoroutineScope(Dispatchers.Unconfined)) { shaper }
    }

    private fun show(m: SurfaceModel) {
        compose.setContent {
            Box(Modifier.testTag("shot").fillMaxWidth().verticalScroll(rememberScrollState()).background(m.color("background") ?: Color.Black)) {
                ExponentialSurface(m)
            }
        }
        compose.waitForIdle()
        assertEquals(m.issues.toString(), 0, m.issues.size)
    }

    private fun specimen(id: String): JsonValue =
        Fixtures.json("specimens.json")["specimens"]!!.array!!.first { it["id"]?.string == id }["node"]!!

    private fun save(name: String) {
        val dir = System.getenv("EXPONENTIAL_UI_CI_PNG_DIR")?.takeIf { it.isNotEmpty() } ?: return
        File(dir).mkdirs()
        compose.onNodeWithTag("shot").captureRoboImage(File(dir, name).path, RoborazziOptions(taskType = RoborazziTaskType.Record))
    }

    private fun payload(e: SurfaceActionEvent): JsonValue = e.payload ?: e.context

    @Test
    fun theDiffPaintsItsHeaderRowsAndNoteAndFolds() {
        val host = Host()
        val m = model(host)
        m.setNested(specimen("exponential-ui-diff").json)
        show(m)
        save("android-diff.png")
        val open = m.nodes.first { it.id == "c0_ttl_diff" }
        // border + header + hairline + 2 + 16 rows × 18 + 2.
        assertEquals(2f + 28f + 1f + 4f + 16 * 18f, m.frame(open.index).height, 1.01f)
        val closed = m.nodes.first { it.id == "c2_closed_diff" }
        assertEquals(2f + 28f, m.frame(closed.index).height, 0.5f)
        // The header: a button named the path then the counts (both ttl.ts Diffs).
        val headers = compose.onAllNodesWithContentDescription("src/cache/ttl.ts +4 −2", useUnmergedTree = true)
        assertEquals(2, headers.fetchSemanticsNodes().size)
        assertEquals(Role.Button, headers[0].fetchSemanticsNode().config[SemanticsProperties.Role])
        // Rows read `added` / `removed` before their text; gaps their string.
        compose.onNodeWithContentDescription("added   const row = db.get(key)", useUnmergedTree = true).fetchSemanticsNode()
        compose.onNodeWithContentDescription("removed   return 60", useUnmergedTree = true).fetchSemanticsNode()
        compose.onNodeWithContentDescription("3 unchanged lines", useUnmergedTree = true).fetchSemanticsNode()
        // No rows: the note.
        compose.onNodeWithText("Renamed without content changes", useUnmergedTree = true).fetchSemanticsNode()
        // A press flips `open` and fires `change {open}`.
        headers[0].performClick()
        compose.waitForIdle()
        val fold = host.actions.lastOrNull { it.name == "fold" }
        assertEquals(false, fold?.let { payload(it)["open"]?.bool })
        assertEquals(false, m.nodes.first { it.id == "c0_ttl_diff" }.props["open"]?.bool)
        assertEquals(2f + 28f, m.frame(m.nodes.first { it.id == "c0_ttl_diff" }.index).height, 0.5f)
        // A pending / failed Diff's header is no button.
        for (h in compose.onAllNodesWithContentDescription("src/cache/index.ts", useUnmergedTree = true).fetchSemanticsNodes()) {
            assertTrue(SemanticsProperties.Role !in h.config)
        }
    }

    @Test
    fun theGraphPlacesNodesAndSelects() {
        val host = Host()
        val m = model(host)
        m.setNested(specimen("exponential-ui-graph").json)
        show(m)
        save("android-graph.png")
        val graph = m.nodes.first { it.id == "c0_blocks_graph" }
        // Three waves: 4 + 3 × 28 + 2 × 24 + 4.
        assertEquals(140f, m.frame(graph.index).height, 0.5f)
        val subject = compose.onAllNodesWithContentDescription("EXP-15 Diff view in the shell", useUnmergedTree = true)[0].fetchSemanticsNode()
        assertEquals(Role.Button, subject.config[SemanticsProperties.Role])
        assertEquals(true, subject.config[SemanticsProperties.Selected])
        compose.onAllNodesWithContentDescription("EXP-20 Release 0.4", useUnmergedTree = true)[0].performClick()
        compose.waitForIdle()
        assertEquals("release", host.actions.lastOrNull { it.name == "open_issue" }?.let { payload(it)["id"]?.string })
        assertEquals("release", m.nodes.first { it.id == "c0_blocks_graph" }.props["value"]?.string)
    }
}
