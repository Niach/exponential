package com.exponential.app.navigation

import android.app.Application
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
 * #FEED-328 (team-leave.json `landing.phone`): after Leave team the phone
 * leaves the team's settings for the Teams tab's root (the team list), and
 * no tab can restore the left team's screens later.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class TeamLeaveLandingTest {
    private lateinit var nav: TestNavHostController

    @Before
    fun setUp() {
        nav = TestNavHostController(RuntimeEnvironment.getApplication())
        nav.graph = nav.createGraph(startDestination = MainTabs.CHATS) {
            MainTabs.routes.forEach { screen(it) }
            screen(Routes.TEAM_SETTINGS_ROOT_PATTERN)
            screen(Routes.TEAM_SETTINGS_PATTERN)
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

    private fun routes() = nav.currentBackStack.value.map { it.destination.route }

    @Test
    fun leavingFromTheTeamsTabLandsOnTheTeamList() {
        nav.selectTab(MainTabs.TEAMS)
        nav.navigate(Routes.teamSettingsRoot("t1"))
        nav.navigate(Routes.teamSettings("t1", "members"))
        nav.landAfterTeamLeave()
        assertEquals(listOf(null, MainTabs.CHATS, MainTabs.TEAMS), routes())
    }

    @Test
    fun leavingFromAnotherTabDropsTheTeamsTabsSavedStack() {
        // The team's settings sit in the Teams tab, the viewer moved on to
        // Settings, then left from a deep link there.
        nav.selectTab(MainTabs.TEAMS)
        nav.navigate(Routes.teamSettingsRoot("t1"))
        nav.selectTab(MainTabs.SETTINGS)
        nav.navigate(Routes.teamSettings("t1", "members"))
        nav.landAfterTeamLeave()
        assertEquals(listOf(null, MainTabs.CHATS, MainTabs.TEAMS), routes())
        // Re-selecting Settings later restores nothing of the left team.
        nav.selectTab(MainTabs.SETTINGS)
        assertEquals(listOf(null, MainTabs.CHATS, MainTabs.SETTINGS), routes())
    }
}
