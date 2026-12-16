package com.exponential.app.navigation

import android.app.Application
import androidx.navigation.NavDestination
import androidx.navigation.NavDestinationBuilder
import androidx.navigation.NavGraphBuilder
import androidx.navigation.NavType
import androidx.navigation.Navigator
import androidx.navigation.createGraph
import androidx.navigation.testing.TestNavHostController
import com.exponential.app.domain.NeedsYou
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * #EXP-2792 (needs-you.json: a press opens the chat as a detail page): a
 * card's corner button pushes its chat over THE list, the Assistant's chat
 * too, so Back returns to the list (it used to switch to the Assistant tab,
 * dropping the list: Back landed on Chats).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class NeedsYouBackStackTest {
    private lateinit var nav: TestNavHostController

    @Before
    fun setUp() {
        AssistantTab.ref = AssistantRef(agentId = "assistant", sessionId = "assistant-chat")
        nav = TestNavHostController(RuntimeEnvironment.getApplication())
        nav.graph = nav.createGraph(startDestination = MainTabs.CHATS) {
            MainTabs.routes.forEach { screen(it) }
            screen(Routes.CHATS_NEEDS_YOU_PATTERN, NeedsYou.DEEP_LINK)
            screen(Routes.CHAT_PATTERN, "tab", "plan", "card")
        }
    }

    @After
    fun tearDown() {
        AssistantTab.ref = null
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

    private fun routes() = nav.currentBackStack.value.mapNotNull { it.destination.route }

    private fun row(rootId: String, opens: NeedsYou.Opens) = NeedsYou.Row(
        messageId = "m-$rootId", sessionId = rootId, rootId = rootId,
        kind = if (opens == NeedsYou.Opens.Plan) NeedsYou.Kind.Plan else NeedsYou.Kind.Question,
        opens = opens, title = "t", chat = "c", meta = "", age = "1m", createdAt = "",
    )

    private fun openThenBack(row: NeedsYou.Row) {
        nav.navigate(Routes.chatsNeedsYou())
        nav.openFromNeedsYou(row)
        assertEquals(listOf(MainTabs.CHATS, Routes.CHATS_NEEDS_YOU_PATTERN, Routes.CHAT_PATTERN), routes())
        val chat = nav.currentBackStackEntry!!.arguments!!
        assertEquals(row.rootId, chat.getString("sessionId"))
        assertEquals(if (row.opens == NeedsYou.Opens.Card) row.messageId else null, chat.getString("card"))
        assertEquals(if (row.opens == NeedsYou.Opens.Plan) row.messageId else null, chat.getString("plan"))
        nav.popBackStack()
        assertEquals(Routes.CHATS_NEEDS_YOU_PATTERN, nav.currentBackStackEntry?.destination?.route)
    }

    @Test
    fun `back from the Assistant's question returns to the list`() = openThenBack(row("assistant-chat", NeedsYou.Opens.Card))

    @Test
    fun `back from the Assistant's plan returns to the list`() = openThenBack(row("assistant-chat", NeedsYou.Opens.Plan))

    @Test
    fun `back from another chat returns to the list`() = openThenBack(row("other-chat", NeedsYou.Opens.Card))

    @Test
    fun `from a widget's link too`() {
        nav.selectTab(MainTabs.TEAMS)
        nav.launchOnRoot(Routes.chatsNeedsYou("m-assistant-chat"), marker = null)
        nav.openFromNeedsYou(row("assistant-chat", NeedsYou.Opens.Card))
        nav.popBackStack()
        assertEquals(Routes.CHATS_NEEDS_YOU_PATTERN, nav.currentBackStackEntry?.destination?.route)
        assertEquals("m-assistant-chat", nav.currentBackStackEntry?.arguments?.getString(NeedsYou.DEEP_LINK))
    }
}
