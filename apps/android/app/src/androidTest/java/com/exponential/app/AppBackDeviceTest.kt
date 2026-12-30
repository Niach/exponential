package com.exponential.app

import android.graphics.Bitmap
import androidx.activity.BackEventCompat
import androidx.activity.compose.setContent
import androidx.compose.animation.AnimatedContentTransitionScope.SlideDirection
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.performClick
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.navigation.Routes
import com.exponential.app.navigation.openAppScreen
import com.exponential.app.ui.apps.AppEditorViewModel
import com.exponential.app.ui.apps.AppPackageView
import com.exponential.app.ui.components.LocalOverlayToaster
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.Toaster
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import org.junit.Rule
import org.junit.Test

/**
 * #FEED-421 on a device, no backend: a running app's `app_navigate` press on
 * the real host, then the system Back: the gesture's preview shows the app's
 * own previous screen, Back returns to it, and only the next Back leaves the
 * app. With `-e proofShots true` the preview lands in the app's
 * `files/app-back-proof/`.
 */
class AppBackDeviceTest {
    @get:Rule(order = 0)
    val permission = ScreenshotFlow.permissionRule()

    @get:Rule(order = 1)
    val compose = createAndroidComposeRule<MainActivity>()

    /** The list opens the app once: a Back to it must stay there. */
    private var opened = false

    private fun shot(name: String) {
        if (InstrumentationRegistry.getArguments().getString("proofShots") != "true") return
        val bitmap = InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot() ?: return
        val dir = File(compose.activity.filesDir, "app-back-proof").apply { mkdirs() }
        File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun shows(text: String): Boolean =
        compose.onAllNodes(hasText(text), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    private fun waitFor(text: String) = compose.waitUntil(15_000) { shows(text) }

    private fun waitForGone(text: String) = compose.waitUntil(15_000) { !shows(text) }

    private fun run() {
        compose.runOnUiThread {
            compose.activity.setContent {
                ExponentialTheme {
                    val toaster = remember { Toaster() }
                    CompositionLocalProvider(
                        LocalContentColor provides MaterialTheme.colorScheme.onBackground,
                        LocalToaster provides toaster,
                        LocalOverlayToaster provides toaster,
                    ) {
                        val nav = rememberNavController()
                        Box(Modifier.fillMaxSize().statusBarsPadding()) {
                            NavHost(
                                nav,
                                startDestination = "apps",
                                predictivePopEnterTransition = { slideIntoContainer(SlideDirection.End) },
                                predictivePopExitTransition = { slideOutOfContainer(SlideDirection.End) },
                            ) {
                                composable("apps") {
                                    Text("Apps list", Modifier.fillMaxSize())
                                    LaunchedEffect(Unit) {
                                        if (!opened) nav.navigate(Routes.appRun("a1"))
                                        opened = true
                                    }
                                }
                                composable(
                                    Routes.APP_RUN_PATTERN,
                                    arguments = Routes.APP_RUN_ARGS.map { navArgument(it) { type = NavType.StringType; nullable = true; defaultValue = null } },
                                ) { entry ->
                                    AppPackageView(
                                        packageJson = PACKAGE,
                                        appIcon = ExpIcons.navApps,
                                        onOpenTeamSettings = { _, _ -> },
                                        appId = "a1",
                                        teamId = null,
                                        me = null,
                                        grants = false,
                                        readOnly = false,
                                        screen = AppEditorViewModel.ScreenRequest(entry.arguments?.getString("screen"), emptyMap()),
                                        onScreen = { _, _ -> },
                                        onNavigate = { shown, target -> nav.openAppScreen(entry, shown, target) },
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
        compose.waitForIdle()
        waitFor("Watch list")
    }

    private fun back() = compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }

    private fun openRecordings() {
        compose.onNode(hasContentDescription("Recordings").or(hasText("Recordings"))).performClick()
        waitFor("Recorded flats")
        waitForGone("Watch list")
    }

    @Test
    fun backReturnsToTheAppsPreviousScreenThenLeaves() {
        run()
        openRecordings()
        back()
        waitFor("Watch list")
        waitForGone("Recorded flats")
        back()
        waitFor("Apps list")
        waitForGone("Watch list")
    }

    @Test
    fun theBackGesturePreviewsTheAppsPreviousScreen() {
        run()
        openRecordings()
        fun event(progress: Float) = BackEventCompat(0f, 600f, progress, BackEventCompat.EDGE_LEFT)
        val dispatcher = compose.activity.onBackPressedDispatcher
        compose.runOnUiThread { dispatcher.dispatchOnBackStarted(event(0f)) }
        for (step in 1..5) compose.runOnUiThread { dispatcher.dispatchOnBackProgressed(event(step / 10f)) }
        // Mid-gesture both screens are drawn, the list never.
        compose.waitUntil(15_000) { shows("Watch list") && shows("Recorded flats") }
        assert(!shows("Apps list"))
        shot("gesture")
        // Let go early: the shown screen stays.
        compose.runOnUiThread { dispatcher.dispatchOnBackCancelled() }
        waitForGone("Watch list")
        waitFor("Recorded flats")
    }

    private companion object {
        val PACKAGE = """
            {"formatVersion":6,"id":"acme.flats","name":"Flats","version":"1.0.0",
             "catalogId":"${at.exponential.ui.ExponentialUICatalog.catalogId}",
             "screens":[{"template":"watch","title":"Watch"},{"template":"recordings","title":"Archive","nav":false}],
             "templates":{
              "watch":{"components":[
               {"id":"root","component":"Stack","children":["title","open"]},
               {"id":"title","component":"Text","text":"Watch list"},
               {"id":"open","component":"Button","label":"Recordings","on":{"press":{"functionCall":{"@call":"app_navigate","args":{"screen":"recordings"}}}}}]},
              "recordings":{"components":[{"id":"root","component":"Text","text":"Recorded flats"}]}}}
        """.trimIndent()
    }
}
