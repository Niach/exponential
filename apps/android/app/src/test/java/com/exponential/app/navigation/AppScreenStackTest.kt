package com.exponential.app.navigation

import android.app.Application
import androidx.activity.OnBackPressedDispatcher
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.ViewModelStore
import androidx.navigation.NavDestination
import androidx.navigation.NavDestinationBuilder
import androidx.navigation.NavGraphBuilder
import androidx.navigation.NavType
import androidx.navigation.Navigator
import androidx.navigation.createGraph
import androidx.navigation.testing.TestNavHostController
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * #FEED-421 (apps.json THE RUN VIEW): Back inside a running app returns
 * through its own `app_navigate` screens and leaves the app only from the
 * first one.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class AppScreenStackTest {
    private lateinit var nav: TestNavHostController
    private val back = OnBackPressedDispatcher()
    private val owner = object : LifecycleOwner {
        override val lifecycle = LifecycleRegistry(this)
    }

    private val watch = "watch" to emptyMap<String, String>()
    private val recordings = "recordings" to mapOf("flat" to "7")

    @Before
    fun setUp() {
        owner.lifecycle.currentState = Lifecycle.State.RESUMED
        nav = TestNavHostController(RuntimeEnvironment.getApplication())
        nav.setLifecycleOwner(owner)
        nav.setViewModelStore(ViewModelStore())
        nav.setOnBackPressedDispatcher(back)
        nav.graph = nav.createGraph(startDestination = MainTabs.CHATS) {
            MainTabs.routes.forEach { screen(it) }
            screen(Routes.APP_RUN_PATTERN, "appId", *Routes.APP_RUN_ARGS.toTypedArray())
        }
        nav.selectTab(MainTabs.TEAMS)
        nav.navigate(Routes.appRun("a1"))
    }

    private fun NavGraphBuilder.screen(route: String, vararg args: String) {
        val navigator = provider.getNavigator<Navigator<NavDestination>>("test")
        destination(
            NavDestinationBuilder(navigator, route).apply {
                args.forEach { name ->
                    argument(name) {
                        type = NavType.StringType
                        nullable = name != "appId"
                    }
                }
            },
        )
    }

    private fun open(shown: Pair<String, Map<String, String>>, target: Pair<String, Map<String, String>>) =
        nav.openAppScreen(nav.currentBackStackEntry!!, shown, target)

    /** The run view's entries, each its `screen` argument (null = the app's first). */
    private fun appScreens() = nav.currentBackStack.value
        .filter { it.destination.route == Routes.APP_RUN_PATTERN }
        .map { it.arguments?.getString("screen") }

    @Test
    fun backReturnsThroughTheAppsScreens() {
        open(watch, recordings)
        assertEquals(listOf(null, "recordings"), appScreens())
        assertEquals("""{"flat":"7"}""", nav.currentBackStackEntry?.arguments?.getString("params"))
        back.onBackPressed()
        assertEquals(listOf<String?>(null), appScreens())
    }

    @Test
    fun backLeavesTheAppFromItsFirstScreen() {
        open(watch, recordings)
        back.onBackPressed()
        back.onBackPressed()
        assertEquals(emptyList<String?>(), appScreens())
        assertEquals(MainTabs.TEAMS, nav.currentBackStackEntry?.destination?.route)
    }

    @Test
    fun navigatingToTheScreenBeneathGoesBackToIt() {
        // A tab tap had moved the first entry to `list`.
        open("list" to mapOf("b" to "2", "a" to "1"), "form" to emptyMap())
        open("form" to emptyMap(), "list" to mapOf("a" to "1", "b" to "2"))
        assertEquals(listOf<String?>(null), appScreens())
        // Not the screen beneath: one more screen.
        open(watch, recordings)
        open(recordings, "list" to emptyMap())
        assertEquals(listOf(null, "recordings", "list"), appScreens())
    }

    @Test
    fun theShownScreenAndASecondPressOpenNothing() {
        open(watch, watch)
        assertEquals(listOf<String?>(null), appScreens())
        val first = nav.currentBackStackEntry!!
        nav.openAppScreen(first, watch, recordings)
        nav.openAppScreen(first, watch, recordings)
        assertEquals(listOf(null, "recordings"), appScreens())
    }

    @Test
    fun deletingTheAppLeavesEveryScreenOfItAndNoOther() {
        nav.navigate(Routes.appRun("a2"))
        open(watch, recordings)
        nav.leaveApp(nav.currentBackStackEntry!!)
        assertEquals("a1", nav.currentBackStackEntry?.arguments?.getString("appId"))
    }
}
