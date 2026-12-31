package com.exponential.app.ui.onboarding

import android.app.Application
import android.view.View
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.unit.dp
import com.exponential.app.data.api.TeamRepo
import com.exponential.app.domain.TeamSetup
import com.exponential.app.ui.components.RigActivities
import com.exponential.app.ui.theme.ExponentialTheme
import java.util.concurrent.TimeUnit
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
 * #EXP-2766: Danny found the New team flow's repository choice too small to
 * hit on a Pixel 7. Every repository option is a whole-row target at least
 * 48 dp high, a press picks it, the hosted one names the repository it will
 * create, and the primary spans the step's width.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], application = Application::class, qualifiers = "w412dp-h915dp-420dpi")
class TeamSetupBoardStepTest {
    @get:Rule
    val activities = RigActivities()

    private var choice: TeamSetupViewModel.RepoChoice by mutableStateOf(TeamSetupViewModel.RepoChoice.Hosted)
    private var primaryPresses = 0

    private val activity: ComponentActivity by lazy {
        val controller = Robolectric.buildActivity(ComponentActivity::class.java)
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_NoActionBar)
        activities.setup(controller).also { activity ->
            val board = CreateBoardFormState().apply {
                name = "Mobile App"
                prefix = "MOB"
            }
            activity.setContent {
                ExponentialTheme {
                    CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground) {
                        Column(Modifier.fillMaxSize().padding(16.dp)) {
                            BoardStepCard(
                                board = board,
                                boardError = null,
                                onNameChange = {},
                                onPrefixChange = {},
                                linked = listOf(TeamRepo(id = "r1", fullName = "acme/mobile")),
                                choice = choice,
                                onChoose = { choice = it },
                            ) {}
                            TeamSetupNavRow(
                                canGoBack = true,
                                skippable = true,
                                showPrimary = true,
                                primaryLabel = TeamSetup.Copy.Board.CREATE,
                                primaryEnabled = true,
                                busy = false,
                                onBack = {},
                                onSkip = {},
                                onPrimary = { primaryPresses++ },
                            )
                        }
                    }
                }
            }
        }
    }

    private fun pump() {
        val root = activity.window.decorView
        val metrics = activity.resources.displayMetrics
        repeat(8) {
            ShadowLooper.idleMainLooper(50, TimeUnit.MILLISECONDS)
            root.measure(View.MeasureSpec.makeMeasureSpec(metrics.widthPixels, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(metrics.heightPixels, View.MeasureSpec.EXACTLY))
            root.layout(0, 0, metrics.widthPixels, metrics.heightPixels)
        }
    }

    private fun composeRoot(view: View): ViewRootForTest? {
        if (view is ViewRootForTest) return view
        if (view is ViewGroup) for (i in 0 until view.childCount) composeRoot(view.getChildAt(i))?.let { return it }
        return null
    }

    private fun nodes(): List<SemanticsNode> {
        val out = mutableListOf<SemanticsNode>()
        fun walk(node: SemanticsNode) {
            out += node
            node.children.forEach(::walk)
        }
        walk(composeRoot(activity.window.decorView)!!.semanticsOwner.unmergedRootSemanticsNode)
        return out
    }

    private fun tagged(tag: String) = nodes().filter { it.config.getOrNull(SemanticsProperties.TestTag) == tag }

    /** The tagged node's bounds in dp (null = not drawn). */
    private fun bounds(tag: String): Rect? {
        val density = activity.resources.displayMetrics.density
        val r = tagged(tag).maxByOrNull { it.boundsInRoot.width * it.boundsInRoot.height }?.boundsInRoot ?: return null
        return Rect(r.left / density, r.top / density, r.right / density, r.bottom / density)
    }

    private fun click(tag: String) {
        val node = tagged(tag).first { it.config.getOrNull(SemanticsActions.OnClick) != null }
        node.config[SemanticsActions.OnClick].action?.invoke()
        pump()
    }

    private fun texts(): List<String> = nodes().flatMap { n -> n.config.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text } }

    private val options = listOf("team-setup-repo-use-r1", "team-setup-repo-hosted", "team-setup-repo-github", "team-setup-repo-none")

    @Test
    fun `every repository option is a whole-row target of at least 48 dp`() {
        pump()
        val card = bounds("onboarding-board-step")!!
        for (tag in options) {
            val b = bounds(tag)
            assertTrue("$tag is drawn", b != null)
            assertTrue("$tag is ${b!!.height} dp high", b.height >= 47.5f)
            assertTrue("$tag spans the card (${b.width} of ${card.width} dp)", b.width >= card.width - 48f)
        }
    }

    @Test
    fun `a press picks the option`() {
        pump()
        click("team-setup-repo-github")
        assertEquals(TeamSetupViewModel.RepoChoice.Github, choice)
        click("team-setup-repo-none")
        assertEquals(TeamSetupViewModel.RepoChoice.NoCode, choice)
        click("team-setup-repo-use-r1")
        assertEquals(TeamSetupViewModel.RepoChoice.Use("r1"), choice)
        click("team-setup-repo-hosted")
        assertEquals(TeamSetupViewModel.RepoChoice.Hosted, choice)
    }

    @Test
    fun `the new hosted repository names the repository it creates`() {
        pump()
        assertTrue(texts().toString(), "mobile-app" in texts())
    }

    @Test
    fun `one full-width primary, Back and Skip at least 48 dp`() {
        pump()
        val card = bounds("onboarding-board-step")!!
        val primary = bounds(TeamSetup.TestIds.ADVANCE)!!
        assertTrue("primary is ${primary.width} of ${card.width} dp", primary.width >= card.width - 1f)
        assertTrue("primary is ${primary.height} dp high", primary.height >= 44f)
        for (tag in listOf(TeamSetup.TestIds.BACK, TeamSetup.TestIds.SKIP)) {
            val b = bounds(tag)!!
            assertTrue("$tag is ${b.height} dp high", b.height >= 47.5f)
        }
        click(TeamSetup.TestIds.ADVANCE)
        assertEquals(1, primaryPresses)
    }
}
