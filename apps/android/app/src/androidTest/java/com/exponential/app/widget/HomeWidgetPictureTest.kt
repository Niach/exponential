package com.exponential.app.widget

import android.graphics.Bitmap
import android.graphics.Canvas
import android.util.TypedValue
import android.view.View
import android.widget.FrameLayout
import android.widget.TextView
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.domain.HomeWidgets
import java.io.File
import org.junit.Assert.assertEquals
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
            HomeWidgets.NeedsYouInput("p3", "r3", "r3", "pr", "results", "Release Android 0.14.180", "1h"),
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
}
