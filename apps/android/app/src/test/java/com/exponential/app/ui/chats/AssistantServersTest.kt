package com.exponential.app.ui.chats

import com.exponential.app.data.auth.ServerAccount
import com.exponential.app.domain.Chats
import org.junit.Assert.assertEquals
import org.junit.Test

/** #EXP-2782: the server's name in an Assistant row's subtitle only while two or more servers each pin one. */
class AssistantServersTest {
    private fun row(id: String, assistant: Boolean) = Chats.AgentChatRow(
        agentId = id, sessionId = null, name = if (assistant) "Assistant" else id, icon = "bot", color = "zinc",
        assistant = assistant, preview = Chats.ChatPreview("empty", Chats.Copy.PREVIEW_EMPTY), time = "",
        activityAt = null, unreadCount = 0, needsYou = false, busy = false,
    )

    @Test
    fun oneServerChangesNothing() {
        val rows = listOf(row("a1", true), row("a2", false))
        assertEquals(rows, withAssistantServers(listOf("Cloud" to rows)))
    }

    @Test
    fun twoServersButOnlyOneAssistantChangesNothing() {
        val a = listOf(row("a1", true))
        val b = listOf(row("b1", false))
        assertEquals(a + b, withAssistantServers(listOf("Cloud" to a, "home.lan" to b)))
    }

    @Test
    fun twoServersWithAnAssistantEachNameEveryAssistantRowOnly() {
        val a = listOf(row("a1", true), row("a2", false))
        val b = listOf(row("b1", true))
        val out = withAssistantServers(listOf("Cloud" to a, "home.lan" to b))
        assertEquals(listOf("Cloud", null, "home.lan"), out.map { it.server })
        assertEquals(listOf("a1", "a2", "b1"), out.map { it.agentId })
    }

    @Test
    fun labelsAreTheNamesThenHostAndPortThenTheEmail() {
        fun account(id: String, url: String, email: String) = ServerAccount(id = id, instanceUrl = url, token = "t", userEmail = email)
        val labels = serverLabels(
            listOf(
                account("c", "https://app.exponential.at", "x@a.at"),
                account("l1", "http://10.0.2.2:3100", "x@a.at"),
                account("l2", "http://10.0.2.2:3200", "x@a.at"),
                account("s1", "https://team.example", "one@a.at"),
                account("s2", "https://team.example", "two@a.at"),
            ),
        )
        assertEquals(
            mapOf(
                "c" to "Exponential Cloud",
                "l1" to "10.0.2.2:3100",
                "l2" to "10.0.2.2:3200",
                "s1" to "team.example (one@a.at)",
                "s2" to "team.example (two@a.at)",
            ),
            labels,
        )
    }
}
