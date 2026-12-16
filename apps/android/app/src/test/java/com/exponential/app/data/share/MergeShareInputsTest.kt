package com.exponential.app.data.share

import com.exponential.app.data.db.SessionEntity
import com.exponential.app.domain.SessionTree
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** #EXP-2782: the share sheet and long-press shortcuts list every signed-in server. */
class MergeShareInputsTest {
    private fun agent(id: String, assistant: Boolean = false) =
        SessionTree.AgentRow(id, "t", "Agent $id", "", "", busy = false, needsYou = false, assistant = assistant)

    @Test
    fun `no signed-in server lists nothing`() {
        val merged = mergeShareInputs(listOf(ShareInputs(listOf(agent("x")), emptyList(), emptyList(), null)))
        assertNull(merged.me)
        assertEquals(emptyList<SessionTree.AgentRow>(), merged.listed)
    }

    @Test
    fun `every server's agents and chats, the default server first`() {
        val merged = mergeShareInputs(
            listOf(
                ShareInputs(listOf(agent("a-assistant", assistant = true), agent("a1")), listOf(SessionEntity(id = "c1")), listOf(SessionEntity(id = "c1")), "me-a"),
                ShareInputs(emptyList(), emptyList(), emptyList(), null),
                ShareInputs(listOf(agent("b-assistant", assistant = true)), listOf(SessionEntity(id = "c2")), emptyList(), "me-b"),
            ),
        )
        assertEquals("me-a", merged.me)
        assertEquals(listOf("a-assistant", "a1", "b-assistant"), merged.listed.map { it.agentId })
        assertEquals(listOf(true, false, true), merged.listed.map { it.assistant })
        assertEquals(listOf("c1", "c2"), merged.sessions.map { it.id })
        assertEquals(listOf("c1"), merged.shortcut.map { it.id })
    }
}
