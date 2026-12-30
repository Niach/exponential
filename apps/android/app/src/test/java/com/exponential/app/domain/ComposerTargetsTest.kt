package com.exponential.app.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2974 (new-composer.json `$comment`): WHAT IS LIT IS WHAT SEND USES,
 * and the two rules only the comment states, like web's
 * `use-new-composer.test.ts`.
 */
class ComposerTargetsTest {

    private val assistant = NewComposer.TabsAgent("a0", "Assistant", DomainContract.agentRoleAssistant, "u1", 0)
    private val builder = NewComposer.TabsAgent("a1", "Builder", null, null, 1)
    private val release = NewComposer.TabsAgent("a2", "Release", null, null, 2)
    private fun device(id: String, online: Boolean = true) = NewComposer.TabsDevice(id, id, online, coding = true)

    private fun lists(
        agents: List<NewComposer.TabsAgent>? = listOf(assistant, builder, release),
        devices: List<NewComposer.TabsDevice>? = emptyList(),
        launch: String? = null,
        steeringOff: Boolean = false,
        otherAgents: List<NewComposer.TabsAgent> = emptyList(),
        otherDevices: List<NewComposer.TabsDevice> = emptyList(),
    ) = ComposerTargets.Lists(
        agents.orEmpty(), "u1", devices.orEmpty(), agents != null, devices != null, steeringOff, launch, otherAgents, otherDevices,
    )

    private fun lit(pick: ComposerTargets.Pick, lists: ComposerTargets.Lists) = ComposerTargets.resolve(pick, lists).selected

    @Test
    fun `a picked device that goes offline never becomes another one`() {
        val both = lists(devices = listOf(device("mint"), device("macbook")), launch = "macbook")
        val pick = ComposerTargets.settle(ComposerTargets.select("device:mint", "mint"), both, hasContent = true)
        assertEquals("mint", ComposerTargets.sendTo(pick, both)?.id)
        val gone = both.copy(devices = listOf(device("mint", online = false), device("macbook")))
        val after = ComposerTargets.settle(pick, gone, hasContent = true)
        assertEquals("device:mint", lit(after, gone))
        assertEquals("mint is offline.", ComposerTargets.resolve(after, gone).notice)
        assertNull(ComposerTargets.sendTo(after, gone))
        // Back: it works again, on that device.
        assertEquals(NewComposer.Target(NewComposer.TabKind.Device, "mint"), ComposerTargets.sendTo(after, both))
    }

    @Test
    fun `a picked agent that is gone never becomes the Assistant`() {
        val pick = ComposerTargets.settle(ComposerTargets.select("agent:a2", null), lists(), hasContent = true)
        assertEquals("Release", pick.name)
        val gone = lists(agents = listOf(assistant, builder))
        assertEquals("agent:a2", lit(pick, gone))
        assertEquals("Release is not available.", ComposerTargets.resolve(pick, gone).notice)
        assertNull(ComposerTargets.sendTo(pick, gone))
        assertEquals("a2", ComposerTargets.sendTo(pick, lists())?.id)
    }

    @Test
    fun `a restored tab stays while its list loads and when its target is gone`() {
        val pick = ComposerTargets.restore(ComposerTargets.Pick(), "device:old", "homelab")
        val loading = ComposerTargets.resolve(pick, lists(devices = null))
        assertEquals(NewComposer.TargetState.Loading, loading.state)
        assertNull(loading.notice)
        assertNull(ComposerTargets.sendTo(pick, lists(devices = null)))
        val there = lists(devices = listOf(device("macbook")), launch = "macbook")
        assertEquals("homelab is not available.", ComposerTargets.resolve(pick, there).notice)
        assertNull(ComposerTargets.sendTo(pick, there))
        assertEquals("homelab", ComposerTargets.settle(pick, there, hasContent = true).name)
    }

    @Test
    fun `an opener's or a person's tab outranks the restored one, the default made the pick does not`() {
        val seeded = ComposerTargets.opened("issue", null, hasSubject = false)
        assertEquals(seeded, ComposerTargets.restore(seeded, "agent:a1", "Builder"))
        val seeking = ComposerTargets.opened(null, null, hasSubject = true)
        assertEquals(seeking, ComposerTargets.restore(seeking, "agent:a1", "Builder"))
        val auto = ComposerTargets.settle(ComposerTargets.Pick(), lists(), hasContent = true)
        assertTrue(auto.auto)
        assertEquals("agent:a1", ComposerTargets.restore(auto, "agent:a1", "Builder").tab)
    }

    @Test
    fun `the shown default becomes the pick once the draft has content`() {
        val first = lists(agents = listOf(builder, release))
        val empty = ComposerTargets.settle(ComposerTargets.Pick(), first, hasContent = false)
        assertNull(empty.tab)
        // Nothing written: the default may still move.
        val moved = lists(agents = listOf(release))
        assertEquals("agent:a2", lit(empty, moved))
        val written = ComposerTargets.settle(empty, moved, hasContent = true)
        assertEquals("agent:a2", written.tab)
        assertEquals("agent:a2", lit(written, lists()))
    }

    @Test
    fun `never before the lists are in`() {
        val pick = ComposerTargets.settle(ComposerTargets.Pick(), lists(agents = null), hasContent = true)
        assertNull(pick.tab)
        assertEquals("agent:a0", ComposerTargets.settle(pick, lists(), hasContent = true).tab)
    }

    @Test
    fun `a play button's device becomes the pick once it resolves, Send is held until then`() {
        val play = ComposerTargets.opened(null, null, hasSubject = true)
        val loading = lists(devices = null)
        assertEquals(NewComposer.TargetState.Loading, ComposerTargets.resolve(play, loading).state)
        assertNull(ComposerTargets.sendTo(play, loading))
        assertEquals(play, ComposerTargets.settle(play, loading, hasContent = true))
        val here = lists(devices = listOf(device("mint"), device("macbook")), launch = "mint")
        val pick = ComposerTargets.settle(play, here, hasContent = true)
        assertEquals("device:mint", pick.tab)
        // It goes: not another device.
        val gone = lists(devices = listOf(device("mint", online = false), device("macbook")), launch = "macbook")
        assertEquals("device:mint", lit(pick, gone))
        assertNull(ComposerTargets.sendTo(pick, gone))
    }

    @Test
    fun `no device to start on is the default, once the agents are in, and a later device changes nothing`() {
        val play = ComposerTargets.opened(null, null, hasSubject = true)
        val early = lists(agents = null, devices = emptyList())
        assertEquals(play, ComposerTargets.settle(play, early, hasContent = true))
        assertEquals(NewComposer.TargetState.Loading, ComposerTargets.resolve(play, early).state)
        val pick = ComposerTargets.settle(play, lists(), hasContent = true)
        assertEquals("agent:a0", pick.tab)
        assertEquals("agent:a0", lit(pick, lists(devices = listOf(device("mint")), launch = "mint")))
    }

    @Test
    fun `without a relay a play button falls to the default`() {
        val play = ComposerTargets.opened(null, null, hasSubject = true)
        val off = lists(devices = null, steeringOff = true)
        assertEquals("agent:a0", ComposerTargets.settle(play, off, hasContent = true).tab)
    }

    @Test
    fun `a play button that names a device keeps it, offline or not`() {
        val play = ComposerTargets.opened(null, "mint", hasSubject = true)
        val there = lists(devices = listOf(device("mint", online = false), device("macbook")), launch = "macbook")
        assertEquals("device:mint", lit(play, there))
        assertEquals("mint is offline.", ComposerTargets.resolve(play, there).notice)
    }

    @Test
    fun `another server's target is never the default and never a send of this one`() {
        val far = NewComposer.TabsAgent("x1", "Far", null, null, 0)
        val none = lists(agents = emptyList(), otherAgents = listOf(far))
        assertEquals("issue", lit(ComposerTargets.Pick(), none))
        val pick = ComposerTargets.select("agent:x1", "Far")
        assertEquals("agent:x1", lit(pick, none))
        assertTrue(ComposerTargets.settle(pick, none, hasContent = true).follow)
        assertNull(ComposerTargets.sendTo(pick, none))
    }

    @Test
    fun `a device once seen here is not answered by the same one on another server`() {
        val here = lists(devices = listOf(device("mint")), otherDevices = listOf(device("mint")))
        val pick = ComposerTargets.settle(ComposerTargets.select("device:mint", "mint"), here, hasContent = true)
        assertFalse(pick.follow)
        val removed = lists(devices = emptyList(), otherDevices = listOf(device("mint")))
        assertEquals("mint is not available.", ComposerTargets.resolve(pick, removed).notice)
        assertNull(ComposerTargets.sendTo(pick, removed))
    }
}
