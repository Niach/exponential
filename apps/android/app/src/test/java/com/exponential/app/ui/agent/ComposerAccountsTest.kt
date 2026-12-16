package com.exponential.app.ui.agent

import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.domain.NewComposer
import com.exponential.app.domain.SessionTree
import com.exponential.app.navigation.AssistantRef
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * #EXP-2782 (no active account): the New composer's server follows what it
 * holds (ComposerAccounts), and the Assistant tab takes the first server
 * that has an Assistant.
 */
class ComposerAccountsTest {
    private val signedIn = listOf("a", "b")

    @Test
    fun `the route's server wins, then the seed's, then the last used, then the default`() {
        assertEquals("b", ComposerAccounts.resolve(route = "b", seeded = "a", lastUsed = "a", signedIn = signedIn, default = "a"))
        assertEquals("b", ComposerAccounts.resolve(route = null, seeded = "b", lastUsed = "a", signedIn = signedIn, default = "a"))
        assertEquals("b", ComposerAccounts.resolve(route = null, seeded = null, lastUsed = "b", signedIn = signedIn, default = "a"))
        assertEquals("a", ComposerAccounts.resolve(route = null, seeded = null, lastUsed = null, signedIn = signedIn, default = "a"))
    }

    @Test
    fun `a server that is no longer signed in is skipped`() {
        assertEquals("a", ComposerAccounts.resolve(route = null, seeded = null, lastUsed = "gone", signedIn = signedIn, default = "a"))
        assertEquals("a", ComposerAccounts.resolve(route = null, seeded = null, lastUsed = null, signedIn = signedIn, default = "gone"))
        assertNull(ComposerAccounts.resolve(route = null, seeded = null, lastUsed = null, signedIn = emptyList(), default = null))
    }

    private fun agent(id: String, assistant: Boolean = false) = SessionTree.AgentRow(
        agentId = id, teamId = "t", name = id, icon = "bot", color = "#000000", busy = false, needsYou = false, assistant = assistant,
    )

    private fun team(id: String) = TeamEntity(id = id, name = id, slug = id, createdAt = "2026-12-15T00:00:00Z", updatedAt = "2026-12-15T00:00:00Z")

    private val elsewhere = ComposerAccounts.Elsewhere(
        listOf(
            ComposerAccounts.Server(
                account = "b",
                agents = listOf(agent("b-assistant", assistant = true), agent("b-agent")),
                devices = listOf(SteerDevice(deviceId = "b-device", platform = "linux")),
                teams = listOf(team("b-team")),
            ),
        ),
    )

    @Test
    fun `another server's agents and devices are listed, never its Assistant`() {
        assertEquals(listOf("b-agent"), elsewhere.agents.map { it.agentId })
        assertEquals(listOf("b-device"), elsewhere.devices.map { it.deviceId })
        assertEquals(listOf("b-team"), elsewhere.teams.map { it.id })
    }

    @Test
    fun `a tab of another server names it, this server's tabs name none`() {
        val local = setOf(NewComposer.ISSUE_TAB, NewComposer.agentTab("a-agent"), NewComposer.deviceTab("shared"))
        assertEquals("b", elsewhere.accountOfTab(NewComposer.agentTab("b-agent"), local))
        assertEquals("b", elsewhere.accountOfTab(NewComposer.deviceTab("b-device"), local))
        assertNull(elsewhere.accountOfTab(NewComposer.agentTab("b-assistant"), local))
        assertNull(elsewhere.accountOfTab(NewComposer.agentTab("a-agent"), local))
        assertNull(elsewhere.accountOfTab(NewComposer.ISSUE_TAB, local))
        // A device on both servers under one id stays this server's.
        val both = ComposerAccounts.Elsewhere(listOf(elsewhere.servers.single().copy(devices = listOf(SteerDevice(deviceId = "shared", platform = "linux")))))
        assertNull(both.accountOfTab(NewComposer.deviceTab("shared"), local))
    }

    @Test
    fun `a press on another server's team moves the composer there with just it`() {
        val local = listOf("a-team", "a-other")
        assertEquals(
            ComposerAccounts.TeamPress.Move("b", "b-team"),
            ComposerAccounts.teamPress(null, "${NewComposer.ALL},b-team", local, elsewhere),
        )
        assertEquals(
            ComposerAccounts.TeamPress.Move("b", "b-team"),
            ComposerAccounts.teamPress(listOf("a-team"), "a-team,b-team", local, elsewhere),
        )
    }

    @Test
    fun `a press on this server's team is the filter's own rule`() {
        val local = listOf("a-team", "a-other")
        assertEquals(
            ComposerAccounts.TeamPress.Local(teamFilterChange(null, "${NewComposer.ALL},a-team", local)),
            ComposerAccounts.teamPress(null, "${NewComposer.ALL},a-team", local, elsewhere),
        )
        assertEquals(
            ComposerAccounts.TeamPress.Local(teamFilterChange(listOf("a-team"), "", local)),
            ComposerAccounts.teamPress(listOf("a-team"), "", local, elsewhere),
        )
    }

    @Test
    fun `the Assistant tab takes the first server that has one`() {
        val onB = AssistantRef("b-assistant", "b-chat", "b")
        assertEquals(onB, AssistantRef.pick(listOf(null, onB)))
        val onA = AssistantRef("a-assistant", null, "a")
        assertEquals(onA, AssistantRef.pick(listOf(onA, onB)))
        assertNull(AssistantRef.pick(listOf(null, null)))
    }

    @Test
    fun `the server resolves once something is signed in and again when it is signed out`() {
        assertEquals(false, ComposerAccounts.needsResolve(null, emptyList()))
        assertEquals(true, ComposerAccounts.needsResolve(null, signedIn))
        assertEquals(false, ComposerAccounts.needsResolve("a", signedIn))
        assertEquals(true, ComposerAccounts.needsResolve("c", signedIn))
    }

    @Test
    fun `only a composer on another server than it opened on is moved`() {
        assertEquals(false, ComposerAccounts.moved(null, "a"))
        assertEquals(false, ComposerAccounts.moved("a", "a"))
        assertEquals(true, ComposerAccounts.moved("a", "b"))
        assertEquals(false, ComposerAccounts.moved("a", null))
    }
}
