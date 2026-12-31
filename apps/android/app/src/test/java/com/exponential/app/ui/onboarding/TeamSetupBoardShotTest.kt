package com.exponential.app.ui.onboarding

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.exponential.app.data.api.TeamRepo
import com.exponential.app.domain.TeamSetup
import com.exponential.app.ui.components.RigActivities
import com.exponential.app.ui.theme.AppBackground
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
 * #EXP-2766: the New team flow's board step (team-setup.json BOARD) as a
 * phone draws it, the emulator-free picture of the step whose repository
 * choice Danny found too small (the Pixel 7's 412 dp width at 420 dpi).
 * `EXP_ANDROID_SHOTS=<dir> ./gradlew :app:testProductionDebugUnitTest
 * --tests '*TeamSetupBoardShotTest*'` writes `<dir>/team-setup-board*.png`;
 * without it the test is skipped.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], application = Application::class, qualifiers = "w412dp-h915dp-420dpi")
class TeamSetupBoardShotTest {
    @get:Rule
    val activities = RigActivities()

    @Test
    fun `the board step, a new hosted repository picked`() = shot("team-setup-board", TeamSetupViewModel.RepoChoice.Hosted, emptyList())

    @Test
    fun `the board step with a linked repository`() = shot(
        "team-setup-board-linked",
        TeamSetupViewModel.RepoChoice.Use("r1"),
        listOf(TeamRepo(id = "r1", fullName = "acme/mobile")),
    )

    private fun shot(name: String, initial: TeamSetupViewModel.RepoChoice, linked: List<TeamRepo>) {
        val dir = System.getenv("EXP_ANDROID_SHOTS")
        assumeTrue("EXP_ANDROID_SHOTS unset", !dir.isNullOrBlank())
        val controller = Robolectric.buildActivity(ComponentActivity::class.java)
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_NoActionBar)
        val activity = activities.setup(controller)
        val board = CreateBoardFormState().apply {
            this.name = "Mobile"
            prefix = "MOB"
        }
        activity.setContent {
            ExponentialTheme {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground) {
                    AppBackground {
                        var choice by remember { mutableStateOf(initial) }
                        // The frame as TeamSetupFlow lays it out: the step
                        // scrolls, the buttons are pinned under it.
                        Column(Modifier.fillMaxSize().padding(top = 24.dp)) {
                        Column(
                            Modifier.fillMaxWidth().weight(1f).padding(TeamSetup.PHONE_PADDING.dp),
                            verticalArrangement = Arrangement.spacedBy(16.dp),
                        ) {
                            TeamSetupTopRow(TeamSetup.Copy.progress(TeamSetup.Entry.NewTeam, TeamSetup.Step.Board), onClose = {})
                            BoardStepCard(
                                board = board,
                                boardError = null,
                                onNameChange = { board.name = it },
                                onPrefixChange = { board.prefix = it },
                                linked = linked,
                                choice = choice,
                                onChoose = { choice = it },
                            ) {}
                            SignedInFooter(email = "dana@example.com", onSignOut = {})
                        }
                        Column(Modifier.padding(start = TeamSetup.PHONE_PADDING.dp, end = TeamSetup.PHONE_PADDING.dp, bottom = 40.dp)) {
                            TeamSetupNavRow(
                                canGoBack = false,
                                skippable = true,
                                showPrimary = true,
                                primaryLabel = TeamSetup.Copy.Board.CREATE,
                                primaryEnabled = true,
                                busy = false,
                                onBack = {},
                                onSkip = {},
                                onPrimary = {},
                            )
                        }
                        }
                    }
                }
            }
        }
        val root = activity.window.decorView
        val metrics = activity.resources.displayMetrics
        val width = metrics.widthPixels
        val height = metrics.heightPixels
        repeat(30) {
            ShadowLooper.idleMainLooper(50, TimeUnit.MILLISECONDS)
            Thread.sleep(20)
            root.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
            root.layout(0, 0, width, height)
        }
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bitmap))
        val out = File(dir!!, "$name.png")
        out.parentFile?.mkdirs()
        out.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
