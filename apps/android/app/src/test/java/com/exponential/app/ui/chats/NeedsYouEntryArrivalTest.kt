package com.exponential.app.ui.chats

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.exponential.app.domain.Chats
import com.exponential.app.domain.NeedsYou
import com.exponential.app.ui.components.ComposeRig
import com.exponential.app.ui.components.ComposeRigTest
import com.exponential.app.ui.styleguide.ChatListSpecimen
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * #EXP-2792: on a first sign-in the Chats list fills in pieces (seen on an
 * emulator against a seeded stack: the apps, then the team agents with the
 * chats, then the Assistant's conversation and the cards Needs you counts).
 * A lazy list keeps the row it showed on top in place, so the Agents section
 * and the Needs you entry came in out of sight ABOVE the top and showed only
 * after a restart. A list resting at its top stays at its top.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w412dp-h915dp-420dpi", application = android.app.Application::class)
class NeedsYouEntryArrivalTest : ComposeRigTest() {
    private var needsYou by mutableIntStateOf(0)
    private var agents by mutableStateOf(emptyList<Chats.AgentChatRow>())
    private var list by mutableStateOf(Chats.ChatList(emptyList()))

    private fun rig(): ComposeRig = mount {
        ChatsContent(
            list = list, agentRows = agents, appRows = ChatListSpecimen.APP_ROWS,
            agentOf = { null }, onOpenChat = {}, onLongPressChat = {}, onLongPressAgent = {}, onOpenInbox = {},
            inboxUnread = 0, needsYouCount = needsYou,
        )
    }

    private val teamAgents = ChatListSpecimen.AGENT_ROWS.filterNot { it.assistant }

    @Test
    fun `rows that sync in above the top of a list resting there come into view`() {
        val rig = rig()
        assertEquals("the apps come first", Chats.Copy.SECTION_APPS, rig.texts().first())
        // The team agents and the chats land together.
        agents = teamAgents
        list = ChatListSpecimen.LIST
        rig.pump()
        assertEquals("the Agents section is the top row", Chats.Copy.SECTION_AGENTS, rig.texts().first())
        // Then the Assistant's conversation and its waiting cards.
        agents = ChatListSpecimen.AGENT_ROWS
        needsYou = 4
        rig.pump()
        val entry = rig.bounds(NeedsYou.TestIds.ENTRY)
        assertNotNull("the Needs you entry is drawn", entry)
        assertEquals("…as the top row", NeedsYou.Copy.ENTRY, rig.texts().first())
        assertEquals(listOf(NeedsYou.Copy.ENTRY, "4", Chats.Copy.SECTION_AGENTS, "Assistant"), rig.texts().take(4))
    }

    @Test
    fun `a list scrolled down stays where its reader left it`() {
        agents = teamAgents
        list = ChatListSpecimen.LIST
        val rig = rig()
        rig.scrollTo(com.exponential.app.domain.SessionTree.ListCopy.TEST_ID_LIST, 3)
        val top = rig.texts().first()
        needsYou = 4
        agents = ChatListSpecimen.AGENT_ROWS
        rig.pump()
        assertNull("nothing jumps the reader back up", rig.bounds(NeedsYou.TestIds.ENTRY))
        assertEquals(top, rig.texts().first())
    }
}
