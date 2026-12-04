package com.exponential.app.navigation

import android.app.Application
import androidx.navigation.NavDestination
import androidx.navigation.NavDestinationBuilder
import androidx.navigation.NavGraphBuilder
import androidx.navigation.Navigator
import androidx.navigation.createGraph
import androidx.navigation.testing.TestNavHostController
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * #EXP-2346: the wizard's done step (a team joined by invite link) lands on
 * that team although the onboarding flag flips AFTER its Open navigated.
 * [host] replays AuthenticatedNav's NavHost: a start that changes = a new
 * graph, which resets the back stack.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class OnboardingDoneLandingTest {
    private lateinit var nav: TestNavHostController
    private val start = AuthenticatedStart()
    private var builtStart: String? = null

    @Before
    fun setUp() {
        nav = TestNavHostController(RuntimeEnvironment.getApplication())
        TeamsTab.consume("t1")
    }

    /** One composition of the authenticated NavHost. */
    private fun host(accountId: String, needsOnboarding: Boolean) {
        val route = start.route(accountId, needsOnboarding)
        if (route == builtStart) return
        builtStart = route
        nav.graph = nav.createGraph(startDestination = route) {
            screen(AuthenticatedStart.ONBOARDING)
            MainTabs.routes.forEach { screen(it) }
        }
    }

    private fun NavGraphBuilder.screen(route: String) {
        val navigator = provider.getNavigator<Navigator<NavDestination>>("test")
        destination(NavDestinationBuilder(navigator, route))
    }

    private fun routes() = nav.currentBackStack.value.map { it.destination.route }

    @Test
    fun theJoinedTeamOpensAcrossTheFlagFlip() {
        host("a1", needsOnboarding = true)
        assertEquals(listOf(null, AuthenticatedStart.ONBOARDING), routes())
        // Open {team}: navigation first, the flag's flip lands next frame.
        nav.landAfterOnboarding("t1")
        host("a1", needsOnboarding = false)
        assertEquals(listOf(null, MainTabs.CHATS, MainTabs.TEAMS), routes())
        assertEquals("t1", TeamsTab.landing.value)
    }

    @Test
    fun anAccountSwitchReReadsTheStart() {
        host("a1", needsOnboarding = false)
        assertEquals(listOf(null, MainTabs.CHATS), routes())
        host("a2", needsOnboarding = true)
        assertEquals(listOf(null, AuthenticatedStart.ONBOARDING), routes())
    }

    @Test
    fun doneWithoutATeamLandsOnChats() {
        host("a1", needsOnboarding = true)
        nav.landAfterOnboarding(null)
        host("a1", needsOnboarding = false)
        assertEquals(listOf(null, MainTabs.CHATS), routes())
        assertNull(TeamsTab.landing.value)
    }
}
