package com.exponential.app.widget

import android.graphics.Bitmap
import android.graphics.Canvas
import android.util.TypedValue
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.FrameLayout
import android.widget.TextView
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.data.api.AppWidgetAnswer
import com.exponential.app.domain.HomeWidgets
import java.io.File
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * #EXP-2760: the Needs you widget's real RemoteViews (the placed widget's own
 * drawing) over opened rows: real titles, and `Encrypted chat` only for the
 * row this install could not open. Writes `needs-you-widget.png` into the
 * app's external files dir for the PR picture.
 */
@RunWith(AndroidJUnit4::class)
class HomeWidgetPictureTest {
    @Test
    fun needsYouWidgetShowsOpenedTitles() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val rows = listOf(
            HomeWidgets.NeedsYouInput("m1", "r1", "r1", "plan", "plan", "Ship the Needs you widget fix", "2m"),
            HomeWidgets.NeedsYouInput("m2", "r2", "r2", "question", "card", "Which board gets the ARC issues?", "14m"),
            HomeWidgets.NeedsYouInput("p3", "r3", "r3", "plan", "plan", "Release Android 0.14.180", "1h"),
            HomeWidgets.NeedsYouInput("m4", "r4", "r4", "question", "card", "Keep the old key?", "3h"),
        )
        val views = homeWidgetsRefresher(context).needsYouPreview("me", rows, setOf("r4"), HomeWidgets.CAPACITY_LARGE)
        fun dp(value: Int) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, value.toFloat(), context.resources.displayMetrics).toInt()
        var titles = emptyList<String>()
        instrumentation.runOnMainSync {
            val pad = dp(16)
            val frame = FrameLayout(context).apply { setBackgroundColor(0xFF2B2F36.toInt()); setPadding(pad, pad, pad, pad) }
            val widget = views.apply(context, frame)
            frame.addView(widget, FrameLayout.LayoutParams(dp(360), dp(200)))
            val width = dp(360) + 2 * pad
            val height = dp(200) + 2 * pad
            frame.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
            frame.layout(0, 0, width, height)
            val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
            frame.draw(Canvas(bitmap))
            val out = File(context.getExternalFilesDir(null), "needs-you-widget.png")
            out.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
            val found = mutableListOf<String>()
            fun walk(view: View) {
                if (view is TextView && view.id == com.exponential.app.R.id.home_widget_row_title) found += view.text.toString()
                if (view is android.view.ViewGroup) for (i in 0 until view.childCount) walk(view.getChildAt(i))
            }
            walk(frame)
            titles = found
        }
        assertEquals(
            listOf("Ship the Needs you widget fix", "Which board gets the ARC issues?", "Release Android 0.14.180", HomeWidgets.SEALED_ROW),
            titles,
        )
    }

    /**
     * #VAPP-358 (home-widgets.json APP): an app's widget as placed: small open
     * and logged, a typed one, and the medium one with three buttons. Writes
     * `app-widget.png` for the PR picture.
     */
    @Test
    fun appWidgetShowsTheValueAndItsButtons() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        fun answer(card: HomeWidgets.AppCard) = AppWidgetAnswer(appId = "a", name = "w", appName = "Habits", teamId = "t", card = card)
        val done = HomeWidgets.AppCardAction("Done")
        val walk = HomeWidgets.AppCard("Walk", "heart", "#10B981", "3", null, "day streak", false, listOf(done))
        val weight = HomeWidgets.AppCard(
            "Weight", "scale", "#60A5FA", "72.5", "kg", "today", false,
            listOf(HomeWidgets.AppCardAction("Log weight", HomeWidgets.AppCardInput("number", "72.5"))),
        )
        val protein = HomeWidgets.AppCard(
            "Protein", "activity", "#F59E0B", "96", "g", "of 140 g today", false,
            listOf(
                HomeWidgets.AppCardAction("+30 g shake"),
                HomeWidgets.AppCardAction("+20 g snack"),
                HomeWidgets.AppCardAction("Log…", HomeWidgets.AppCardInput("number")),
            ),
        )
        val refresher = appWidgetsRefresher(context)
        fun dp(value: Int) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, value.toFloat(), context.resources.displayMetrics).toInt()
        val texts = mutableListOf<String>()
        // Each button's tap area as a finger finds it (clipped by its parents), and its face.
        val taps = mutableListOf<Int>()
        val faces = mutableListOf<Int>()
        instrumentation.runOnMainSync {
            val frame = FrameLayout(context).apply { setBackgroundColor(0xFF2B2F36.toInt()) }
            fun place(answer: AppWidgetAnswer, small: Boolean, x: Int, y: Int, w: Int) {
                val view = refresher.preview(answer, small).apply(context, frame)
                frame.addView(view, FrameLayout.LayoutParams(dp(w), dp(168)).apply { leftMargin = dp(x); topMargin = dp(y) })
            }
            place(answer(walk), true, 16, 16, 168)
            place(answer(walk.copy(value = "4", done = true)), true, 200, 16, 168)
            place(answer(weight), true, 16, 200, 168)
            place(answer(protein), false, 16, 384, 352)
            val width = dp(384)
            val height = dp(568)
            frame.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
            frame.layout(0, 0, width, height)
            val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
            frame.draw(Canvas(bitmap))
            File(context.getExternalFilesDir(null), "app-widget.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
            fun walkViews(view: View) {
                if (view is TextView && (view.id == com.exponential.app.R.id.home_widget_app_value || view.id == com.exponential.app.R.id.home_widget_app_button_title)) texts += view.text.toString()
                if (view.id == com.exponential.app.R.id.home_widget_app_button_tap) taps += reach(view, frame)
                if (view.id == com.exponential.app.R.id.home_widget_app_button) faces += view.height
                if (view is android.view.ViewGroup) for (i in 0 until view.childCount) walkViews(view.getChildAt(i))
            }
            walkViews(frame)
        }
        assertEquals(listOf("3", "Done", "4", HomeWidgets.LOGGED, "72.5 kg", "Log weight", "96 g", "+30 g shake", "+20 g snack", "Log…"), texts)
        assertEquals(List(6) { dp(HomeWidgets.LOOK_BUTTON_HEIGHT) }, faces)
        // Alone: 48dp; three in a row share the gaps between them.
        assertTrue("$taps", taps.take(3).all { it >= dp(48) - 1 })
        assertTrue("$taps", taps.drop(3).all { it >= dp(HomeWidgets.LOOK_BUTTON_HEIGHT) + dp(4) - 1 })
    }

    /** The height of [view] left after every parent up to [root] has clipped it. */
    private fun reach(view: View, root: View): Int {
        var top = 0
        var bottom = view.height
        var at = view
        while (at !== root) {
            val parent = at.parent as View
            top = maxOf(top + at.top, 0)
            bottom = minOf(bottom + at.top, parent.height)
            at = parent
        }
        return bottom - top
    }

    /** #VAPP-358: the typed value's dialog. Writes `app-widget-input.png` for the PR picture. */
    @Test
    fun aTypedButtonOpensItsDialog() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val card = HomeWidgets.AppCard(
            "Weight", "scale", "#60A5FA", "72.5", "kg", "today", false,
            listOf(HomeWidgets.AppCardAction("Log weight", HomeWidgets.AppCardInput("number", "72.5"))),
        )
        val placed = PlacedAppWidget("none", "a", "w", AppWidgetAnswer(appId = "a", name = "w", appName = "Habits", teamId = "t", card = card))
        HomeWidgetPrefs.setApp(context, PLACED, Json.encodeToString(PlacedAppWidget.serializer(), placed))
        try {
            ActivityScenario.launch<AppWidgetInputActivity>(AppWidgetInputActivity.intent(context, PLACED, 0)).use {
                val shown = { instrumentation.uiAutomation.rootInActiveWindow.shows("Log weight") }
                val until = System.currentTimeMillis() + 10_000
                while (!shown() && System.currentTimeMillis() < until) Thread.sleep(200)
                val opened = shown()
                Thread.sleep(2_000)
                val shot = instrumentation.uiAutomation.takeScreenshot()
                File(context.getExternalFilesDir(null), "app-widget-input.png").outputStream().use { out -> shot.compress(Bitmap.CompressFormat.PNG, 100, out) }
                assertTrue(opened)
            }
        } finally {
            HomeWidgetPrefs.clear(context, PLACED)
        }
    }

    /** Compose's nodes answer no search by text: walk them. */
    private fun AccessibilityNodeInfo?.shows(text: String): Boolean =
        this != null && (this.text?.toString() == text || (0 until childCount).any { getChild(it).shows(text) })

    private companion object {
        /** No widget of the launcher's has this id. */
        const val PLACED = 990_001
    }
}
