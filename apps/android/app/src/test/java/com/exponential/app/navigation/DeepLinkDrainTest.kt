package com.exponential.app.navigation

import android.app.Application
import androidx.navigation.NavDestination
import androidx.navigation.NavDestinationBuilder
import androidx.navigation.NavGraphBuilder
import androidx.navigation.NavType
import androidx.navigation.Navigator
import androidx.navigation.createGraph
import androidx.navigation.testing.TestNavHostController
import com.exponential.app.data.push.DeepLinkBus
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * #ERR-44: a deep link that arrives before the NavHost has set its graph
 * (Android 0.14.165 crashed at launch: "Cannot navigate to chats. Navigation
 * graph has not been set for NavController", launchOnRoot → selectTab)
 * waits in the bus until the graph is set, then lands ONCE. Without the
 * drain's wait, both cold and warm tests throw that crash.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class DeepLinkDrainTest {
    private lateinit var bus: DeepLinkBus

    @Before
    fun setUp() {
        AssistantTab.ref = null
        bus = DeepLinkBus()
    }

    /** A controller with no graph yet: the NavHost has not composed. */
    private fun controller() = TestNavHostController(RuntimeEnvironment.getApplication())

    /** What the NavHost does on its first composition. */
    private fun TestNavHostController.setAuthenticatedGraph() {
        graph = createGraph(startDestination = MainTabs.CHATS) {
            MainTabs.routes.forEach { screen(it) }
            screen(Routes.SESSION_PATTERN)
            screen(ISSUE_ROUTE, "comment")
        }
    }

    private fun NavGraphBuilder.screen(route: String, vararg optional: String) {
        val navigator = provider.getNavigator<Navigator<NavDestination>>("test")
        destination(
            NavDestinationBuilder(navigator, route).apply {
                optional.forEach { name ->
                    argument(name) {
                        type = NavType.StringType
                        nullable = true
                    }
                }
            },
        )
    }

    private fun TestNavHostController.routes() = currentBackStack.value.map { it.destination.route }

    /** AppNavHost's drain, with its notification-tap branches. */
    private suspend fun TestNavHostController.drain(ready: Boolean = true, applied: MutableList<DeepLinkBus.Target>) =
        drainDeepLink(bus.target.value, ready, consume = bus::consume) { target ->
            applied += target
            when (target) {
                is DeepLinkBus.Target.Session -> this@drain.launchOnRoot(Routes.session(target.id), marker = null)
                is DeepLinkBus.Target.Issue -> this@drain.launchIssueOnRoot(target.id, marker = null, commentId = target.comment)
                else -> error("unexpected $target")
            }
        }

    @Test
    fun aColdStartNotificationTapWaitsForTheGraphThenLandsOnce() = runTest {
        // MainActivity.onCreate publishes the tap before setContent composes.
        bus.openSession("s1", rooted = true)
        val nav = controller()
        val applied = mutableListOf<DeepLinkBus.Target>()
        val drain = launch { nav.drain(applied = applied) }
        runCurrent()
        // No graph yet: nothing navigated, the link still waits in the bus.
        assertTrue(applied.isEmpty())
        assertEquals(DeepLinkBus.Target.Session("s1", rooted = true), bus.target.value)
        assertTrue(nav.currentBackStack.value.isEmpty())

        nav.setAuthenticatedGraph()
        drain.join()
        assertEquals(listOf(null, MainTabs.CHATS, Routes.SESSION_PATTERN), nav.routes())
        assertEquals("s1", nav.currentBackStackEntry?.arguments?.getString("sessionId"))
        assertNull(bus.target.value)
        // The effect restarting afterwards finds nothing: applied exactly once.
        nav.drain(applied = applied)
        assertEquals(1, applied.size)
        assertEquals(listOf(null, MainTabs.CHATS, Routes.SESSION_PATTERN), nav.routes())
    }

    @Test
    fun aWarmStartLinkOnAFreshControllerWaitsThenLandsOnce() = runTest {
        val applied = mutableListOf<DeepLinkBus.Target>()
        // The first activity drained a tap on its live graph.
        val first = controller().apply { setAuthenticatedGraph() }
        bus.openSession("s1", rooted = true)
        first.drain(applied = applied)
        assertEquals(Routes.SESSION_PATTERN, first.currentBackStackEntry?.destination?.route)

        // The process lives on; onNewIntent delivers the next tap while the
        // recreated activity's NavHost has no graph yet (and, first, while
        // the update-required screen holds the drain: not ready).
        bus.openIssue("i2", comment = "c2", rooted = true)
        val second = controller()
        second.drain(ready = false, applied = applied)
        assertEquals(1, applied.size)
        val drain = launch { second.drain(applied = applied) }
        runCurrent()
        assertEquals(1, applied.size)
        assertEquals(DeepLinkBus.Target.Issue("i2", comment = "c2", rooted = true), bus.target.value)

        second.setAuthenticatedGraph()
        drain.join()
        assertEquals(listOf(null, MainTabs.CHATS, ISSUE_ROUTE), second.routes())
        assertEquals("c2", second.currentBackStackEntry?.arguments?.getString("comment"))
        assertNull(bus.target.value)
        second.drain(applied = applied)
        assertEquals(2, applied.size)

        // A further warm tap on the live graph lands at once.
        bus.openSession("s3", rooted = true)
        second.drain(applied = applied)
        assertEquals(listOf(null, MainTabs.CHATS, Routes.SESSION_PATTERN), second.routes())
        assertEquals(3, applied.size)
        assertNull(bus.target.value)
    }
}
