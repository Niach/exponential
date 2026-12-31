package com.exponential.app.ui.components

import android.app.Application
import android.view.View
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.util.concurrent.TimeUnit
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowLooper

/**
 * #EXP-2702: a bottom-row `subtle` Select hugs its value. The New composer's
 * row can lay a field out narrow for a frame (the row entering), and the host
 * pinned the surface to the trigger's width: a `subtle` trigger is at most as
 * wide as its surface, so it stayed narrow and its value ellipsized
 * (`Reposit…`) while the row had room. Once the slot has room the trigger
 * takes its content's width again, and the host takes exactly that.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], application = Application::class, qualifiers = "w360dp-h800dp-360dpi")
class GenUiSelectHugTest {
    @get:Rule
    val activities = RigActivities()

    private val props = buildJsonObject {
        put("triggerVariant", "subtle")
        put("name", "repository")
        put("label", "Repository")
        put("placeholder", "Repository")
        put("value", "")
        put("options", JsonArray(listOf(buildJsonObject { put("label", "acme/mobile"); put("value", "r1") })))
    }

    /** A Select holding [value] of a short (`r1`) and a long (`r2`) option. */
    private fun valued(value: String) = buildJsonObject {
        put("triggerVariant", "subtle")
        put("name", "repository")
        put("label", "Repository")
        put("placeholder", "Repository")
        put("value", value)
        put("options", JsonArray(listOf(
            buildJsonObject { put("label", "ab"); put("value", "r1") },
            buildJsonObject { put("label", "acme/mobile-platform"); put("value", "r2") },
        )))
    }

    /**
     * The field's width (dp) once settled, after a first frame capped at
     * [first] (null = never capped); [then] = props swapped in after it settled.
     */
    private fun hugged(first: Dp?, start: JsonObject = props, then: JsonObject? = null): Float {
        val cap = mutableStateOf(first)
        val current = mutableStateOf(start)
        var width = 0
        val activity = activities.setup(Robolectric.buildActivity(ComponentActivity::class.java))
        activity.setContent {
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                Box(cap.value?.let { Modifier.widthIn(max = it) } ?: Modifier) {
                    Box(Modifier.onSizeChanged { width = it.width }) {
                        GenUiSelect("hug-test", current.value, onChange = {}, modifier = Modifier.widthIn(max = 220.dp))
                    }
                }
            }
        }
        val root = activity.window.decorView
        val metrics = activity.resources.displayMetrics
        fun settle() = repeat(20) {
            ShadowLooper.idleMainLooper(50, TimeUnit.MILLISECONDS)
            root.measure(View.MeasureSpec.makeMeasureSpec(metrics.widthPixels, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(metrics.heightPixels, View.MeasureSpec.EXACTLY))
            root.layout(0, 0, metrics.widthPixels, metrics.heightPixels)
        }
        settle()
        cap.value = null
        settle()
        if (then != null) {
            current.value = then
            settle()
        }
        return width / metrics.density
    }

    @Test
    fun aSubtleSelectHugsItsValueNotItsSlot() {
        val wide = hugged(null)
        assertTrue("hugs `Repository` + chevron, not the 220 dp slot: $wide", wide in 60f..200f)
    }

    @Test
    fun aNarrowFirstFrameNeverPinsItNarrow() {
        val wide = hugged(null)
        val after = hugged(30.dp)
        assertTrue("hugs its value, not the slot: $after", after in 60f..200f)
        assertEquals("after a 30 dp first frame it hugs its value again", wide, after, 1f)
    }

    @Test
    fun aLongerValueGrowsBackAfterAShortOne() {
        val short = hugged(null, valued("r1"))
        val long = hugged(null, valued("r2"))
        val grown = hugged(null, valued("r1"), then = valued("r2"))
        assertTrue("the long value is wider: $short vs $long", long > short + 40f)
        assertEquals("a value resolved after the first layout takes its own width", long, grown, 1f)
    }
}
