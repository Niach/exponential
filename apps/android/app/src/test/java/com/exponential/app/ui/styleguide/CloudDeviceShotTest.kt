package com.exponential.app.ui.styleguide

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import com.exponential.app.ui.components.RigActivities
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import java.util.concurrent.TimeUnit
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowLooper

/**
 * #EXP-2369: the `cloud-device` view (`sg_cloud-device`) drawn by
 * Robolectric's native graphics, the emulator-free twin of the styleguide
 * lane's capture (the same [CloudDeviceSpecimenScreen] in the same theme, the
 * Medium Phone's 412 dp width at 420 dpi, tall enough for the whole
 * specimen; no status bar). `EXP_ANDROID_SHOTS=<dir> ./gradlew
 * :app:testProductionDebugUnitTest --tests '*CloudDeviceShotTest*'` writes
 * `<dir>/cloud-device.png`; without it the test is skipped.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], application = Application::class, qualifiers = "w412dp-h1600dp-420dpi")
class CloudDeviceShotTest {
    @get:Rule
    val activities = RigActivities()

    @Test
    fun `the cloud-device specimen renders`() {
        val dir = System.getenv("EXP_ANDROID_SHOTS")
        assumeTrue("EXP_ANDROID_SHOTS unset", !dir.isNullOrBlank())
        val controller = Robolectric.buildActivity(ComponentActivity::class.java)
        // The app's screens draw edge to edge, no action bar.
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_NoActionBar)
        val activity = activities.setup(controller)
        activity.setContent {
            ExponentialTheme {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground) {
                    CloudDeviceSpecimenScreen()
                }
            }
        }
        val root = activity.window.decorView
        val metrics = activity.resources.displayMetrics
        val width = metrics.widthPixels
        val height = metrics.heightPixels
        // genUI's Alert (the hours-used-up state) lays out off the first
        // frame: let frames and the surface's work run before the picture.
        repeat(40) {
            ShadowLooper.idleMainLooper(50, TimeUnit.MILLISECONDS)
            Thread.sleep(25)
            root.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
            root.layout(0, 0, width, height)
        }
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bitmap))
        val out = File(dir!!, "cloud-device.png")
        out.parentFile?.mkdirs()
        out.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
