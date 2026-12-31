package at.exponential.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import at.exponential.ui.compose.ExponentialSurface
import at.exponential.ui.compose.isSlidingIndicator
import at.exponential.ui.compose.segmentedDrawsIndicator
import at.exponential.ui.compose.slidingFrame
import at.exponential.ui.json.JsonValue
import at.exponential.ui.measure.FontResolver
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.SurfaceOptions
import at.exponential.ui.model.SurfaceSettings
import at.exponential.ui.model.closeSubmenu
import at.exponential.ui.model.press
import at.exponential.ui.model.segmentedSelect
import at.exponential.ui.theme.Mode
import at.exponential.ui.theme.PaintStyle
import at.exponential.ui.theme.ThemeHandle
import com.github.takahirom.roborazzi.RoborazziOptions
import com.github.takahirom.roborazzi.RoborazziTaskType
import com.github.takahirom.roborazzi.captureRoboImage
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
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
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * #EXP-2696 (docs/round-10-contract.md) on the Compose painter: the Tabs'
 * sliding `indicator` part (never a Carousel's dots; its frame tweens), the
 * Segmented's painter-drawn indicator, the padded `bar` agreeing with the
 * core, two submenu levels and the phone sheet's Back row.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w390dp-h800dp-xhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class Round10Test {
    @get:Rule
    val compose = createComposeRule()

    @Before
    fun setUp() = Fixtures.require()

    private val density: Float get() = RuntimeEnvironment.getApplication().resources.displayMetrics.density

    private fun SurfaceModel.idx(id: String): Int = indexOf(id) ?: error("no node $id")

    private fun SurfaceModel.has(id: String): Boolean = indexOf(id)?.let { node(it) }?.let { !it.removed && !it.hidden } == true

    private fun model(json: String, settings: SurfaceSettings = SurfaceSettings(reducedMotion = false)): SurfaceModel {
        val shaper = robolectricShaper(FontResolver { null }, density)
        val m = SurfaceModel("r10", SurfaceOptions(theme = ThemeHandle.builtin("exponential"), mode = Mode.Dark, settings = settings), RecordingHost(), CoroutineScope(Dispatchers.Unconfined)) { shaper }
        m.setNested(json)
        return m
    }

    private fun render(m: SurfaceModel) {
        compose.setContent {
            Box(Modifier.testTag("shot").fillMaxWidth().background(m.color("background") ?: Color.Black)) { ExponentialSurface(m) }
        }
        compose.waitForIdle()
    }

    private fun capture(name: String): Bitmap {
        val file = File("build/tmp/round10/$name.png")
        file.parentFile.mkdirs()
        compose.onNodeWithTag("shot").captureRoboImage(file.path, RoborazziOptions(taskType = RoborazziTaskType.Record))
        return BitmapFactory.decodeFile(file.absolutePath)
    }

    private fun near(a: Int, b: Int, tol: Int = 14) = listOf(16, 8, 0).all { abs((a shr it and 255) - (b shr it and 255)) <= tol }

    private fun tabs(variant: String) = """{"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"}, "children": [
        {"id": "tabs", "component": "Tabs", "props": {"variant": "$variant", "value": "assistant", "tabs": [
            {"label": "Issue", "value": "issue", "icon": "ui-issue"},
            {"label": "Assistant", "value": "assistant"},
            {"label": "Reviewer", "value": "reviewer", "icon": "bot", "iconColor": "${'$'}color.chart4"},
            {"label": "MacBook", "value": "macbook", "separatorBefore": true}]}}]}"""

    @Test
    fun theTabsIndicatorIsNoCarouselDotAndSitsOnTheSelectedTab() {
        for (variant in listOf("pill", "quiet", "strip")) {
            val m = model(tabs(variant))
            m.setViewport(390f, 800f)
            val ind = m.node(m.idx("tabs.indicator"))!!
            assertTrue("$variant: a Tabs indicator", isSlidingIndicator(ind))
            assertFalse("$variant: no focus stop (not a Carousel's dots)", ind.isFocusable)
            assertEquals("$variant: behind the headers", ind.index, m.children[m.idx("tabs.list")].first())
            val header = if (variant == "strip") "item" else "tab"
            val f = m.frame(ind.index)
            val t = m.frame(m.idx("tabs.$header.1"))
            assertEquals("$variant: on the selected header", t, f)
            assertFalse("$variant: header only = no content", m.has("tabs.content"))
        }
        val m = model(tabs("quiet"))
        m.setViewport(390f, 800f)
        assertTrue("the separator before its tab", m.has("tabs.separator.3"))
        assertEquals("iconColor rides the tab leaf", "\$color.chart4", m.node(m.idx("tabs.tab.2"))!!.props["iconColor"]?.string)
    }

    @Test
    fun slidingFrameTweensFromTheShownFrameAndSnapsWhenReduced() {
        var target by mutableStateOf(Rect(0f, 0f, 40f, 20f))
        var reduced by mutableStateOf(false)
        var shown = Rect.Zero
        val style = PaintStyle(transitionMs = 180f, transitionEasing = listOf(0f, 0f, 1f, 1f))
        compose.mainClock.autoAdvance = false
        compose.setContent { shown = slidingFrame(target, style, reduced) }
        compose.mainClock.advanceTimeByFrame()
        assertEquals("the first paint snaps", Rect(0f, 0f, 40f, 20f), shown)
        target = Rect(100f, 10f, 160f, 30f)
        Snapshot.sendApplyNotifications()
        compose.mainClock.advanceTimeByFrame()
        compose.mainClock.advanceTimeBy(80)
        assertTrue("mid-slide x and width move: $shown", shown.left in 20f..80f && shown.width in 42f..58f && shown.top in 2f..8f)
        val mid = shown
        // A retarget mid-slide starts from the shown frame (no jump).
        target = Rect(0f, 0f, 40f, 20f)
        Snapshot.sendApplyNotifications()
        compose.mainClock.advanceTimeByFrame()
        assertTrue("no jump on a retarget: $mid → $shown", abs(shown.left - mid.left) < 12f)
        compose.mainClock.advanceTimeBy(400)
        assertEquals(Rect(0f, 0f, 40f, 20f), shown)
        reduced = true
        target = Rect(100f, 10f, 160f, 30f)
        Snapshot.sendApplyNotifications()
        compose.mainClock.advanceTimeByFrame()
        compose.mainClock.advanceTimeByFrame()
        assertEquals("reduced motion snaps", Rect(100f, 10f, 160f, 30f), shown)
    }

    @Test
    fun aSingleSegmentedSlidesOneIndicatorBetweenItsItems() {
        assertTrue(segmentedDrawsIndicator(emptyMap()))
        assertFalse(segmentedDrawsIndicator(mapOf("type" to JsonValue.Str("multiple"))))
        val m = model("""{"id": "root", "component": "Box", "style": {"padding": 16}, "children": [
            {"id": "seg", "component": "Segmented", "props": {"variant": "segmented", "value": "b", "items": [
                {"label": "Alpha one", "value": "a"}, {"label": "Bravo two", "value": "b"}]}}]}""")
        render(m)
        val f = m.frame(m.idx("seg"))
        fun at(img: Bitmap, fx: Float) = img.getPixel(((f.left + f.width * fx) * density).roundToInt(), ((f.top + f.height / 2f) * density).roundToInt())
        // Off the labels: the item's start padding.
        val left = 0.06f
        val right = 0.56f
        var img = capture("segmented-b")
        val off = at(img, left)
        val on = at(img, right)
        assertFalse("the indicator on Bravo", near(on, off, 4))
        compose.runOnIdle { m.segmentedSelect(m.idx("seg"), JsonValue.Str("a")) }
        compose.waitForIdle()
        img = capture("segmented-a")
        assertTrue("it slid to Alpha", near(at(img, left), on, 6))
        assertTrue("and left Bravo", near(at(img, right), off, 6))
    }

    @Test
    fun aPaddedBarIsTabBarTallAndTheRailHoldsItsItemsInside() {
        val tabBar = model("""{"id": "r", "component": "Box"}""").control("tabBar", 56f)
        val items = """[{"label": "Chats", "value": "a", "icon": "ui-chat"}, {"label": "Issues", "value": "b", "icon": "ui-issue"}, {"label": "Me", "value": "c", "icon": "ui-person"}]"""
        val bar = model("""{"id": "root", "component": "Box", "children": [{"id": "seg", "component": "Segmented", "props": {"variant": "bar", "value": "a", "items": $items}}]}""")
        bar.setViewport(390f, 800f)
        assertEquals("the bar's border box is \$control.tabBar", tabBar, bar.frame(bar.idx("seg")).height, 0.5f)
        val rail = model("""{"id": "root", "component": "Box", "children": [{"id": "seg", "component": "Segmented", "props": {"variant": "bar", "orientation": "vertical", "value": "a", "items": $items}}]}""")
        rail.setViewport(390f, 800f)
        val f = rail.frame(rail.idx("seg"))
        assertEquals("items × tabBar inside its padding", 3 * tabBar + 8f, f.height, 0.5f)
        assertEquals(80f, f.width, 0.5f)
    }

    private val menu = """{"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"}, "children": [
        {"id": "m", "component": "Menu", "props": {"label": "Options", "items": [
            {"label": "Attach a file", "value": "attach", "keepOpen": true},
            {"label": "Rename", "value": "rename"},
            {"kind": "separator"},
            {"label": "MCP connectors", "kind": "submenu", "items": [
                {"label": "GitHub", "value": "github", "kind": "checkbox", "checked": true},
                {"kind": "separator"},
                {"label": "Add connector", "kind": "submenu", "searchable": true, "items": [{"label": "Figma", "value": "figma", "keepOpen": true}, {"label": "Linear", "value": "linear"}]}]}]},
         "on": {"select": {"event": {"name": "picked"}}},
         "children": [{"id": "t", "component": "Button", "props": {"label": "Options"}}]}]}"""

    @Test
    fun twoSubmenuLevelsCloseFromTheInnerOne() {
        val m = model(menu, SurfaceSettings(hover = true))
        m.setViewport(900f, 800f)
        m.press("t")
        m.press("m.item.3")
        m.press("m.item.3.2")
        assertEquals(3, m.layers.count { it.owner == "m" })
        assertTrue(m.has("m.search.3.2"))
        val inner = m.layers.first { m.node(it.root)?.id == "m.content.3.2" }
        m.closeSubmenu("m", inner)
        assertEquals("only the inner level closed", 2, m.layers.count { it.owner == "m" })
        m.closeSubmenu("m")
        assertEquals(1, m.layers.count { it.owner == "m" })
    }

    @Test
    fun aPhoneSheetShowsTheSubmenuBehindABackRowThatGoesUp() {
        val m = model(menu, SurfaceSettings(hover = false, formFactor = "phone"))
        m.setViewport(390f, 844f)
        m.press("t")
        assertEquals("Drawer", m.layers.firstOrNull { it.owner == "m" }?.kind)
        assertFalse(m.has("m.back"))
        m.press("m.item.3")
        val back = m.node(m.idx("m.back"))!!
        assertTrue(back.pressable)
        assertEquals("the Back row heads the rows", back.index, m.children[m.idx("m.body")].first())
        val label = m.node(m.idx("m.itemLabel.back"))!!
        assertEquals("Back", label.props["text"]?.string)
        assertEquals("ui-chevron-left", label.props["icon"]?.string)
        m.press("m.back")
        assertTrue("up to the menu's rows", m.has("m.item.0"))
        assertFalse(m.has("m.back"))
        assertEquals(1, m.layers.count { it.owner == "m" })
    }
}
