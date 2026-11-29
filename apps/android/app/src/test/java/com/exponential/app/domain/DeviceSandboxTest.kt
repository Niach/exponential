package com.exponential.app.domain

import com.exponential.app.data.api.DeviceOwner
import com.exponential.app.data.api.SteerDevice
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2231: [DeviceSandbox] replays packages/domain-contract/fixtures/
 * device-sandbox.json (every case list and the copy) like web, desktop and
 * iOS do.
 */
class DeviceSandboxTest {
    private val fixture = Json.parseToJsonElement(contractFixtureJson("device-sandbox.json")).jsonObject

    private fun cases(key: String): List<JsonObject> = fixture[key]!!.jsonArray.map { it.jsonObject }
    private fun JsonObject.str(key: String) = this[key]!!.jsonPrimitive.content
    private fun JsonObject.strOrNull(key: String) = (this[key] as? JsonNull)?.let { null } ?: this[key]?.jsonPrimitive?.contentOrNull
    private fun JsonObject.bool(key: String) = this[key]!!.jsonPrimitive.boolean
    private fun JsonObject.strings(key: String) = this[key]!!.jsonArray.map { it.jsonPrimitive.content }

    @Test
    fun `the copy and the keys are the fixture's`() {
        val copy = fixture["copy"]!!.jsonObject
        val c = DeviceSandbox.Copy
        val mine = mapOf(
            "toggle" to c.TOGGLE,
            "doctorLabel" to c.DOCTOR_LABEL,
            "hosts" to c.HOSTS,
            "hostsPlaceholder" to c.HOSTS_PLACEHOLDER,
            "hostInvalid" to c.HOST_INVALID,
            "sessionChip" to c.SESSION_CHIP,
            "offTitle" to c.OFF_TITLE,
            "offBody" to c.OFF_BODY,
            "offConfirm" to c.OFF_CONFIRM,
            "shareTitle" to c.SHARE_TITLE,
            "shareBody" to c.SHARE_BODY,
            "shareConfirm" to c.SHARE_CONFIRM,
            "unavailable" to c.UNAVAILABLE,
            "computerUseOff" to c.COMPUTER_USE_OFF,
            "noToken" to c.NO_TOKEN,
            "rolloutTitle" to c.ROLLOUT_TITLE,
            "rolloutBody" to c.ROLLOUT_BODY,
        )
        assertEquals(copy.keys - "badge", mine.keys)
        for ((key, text) in mine) assertEquals(key, copy.str(key), text)
        val badge = copy["badge"]!!.jsonObject
        assertEquals(badge.str("sandboxed"), c.BADGE_SANDBOXED)
        assertEquals(badge.str("fullAccess"), c.BADGE_FULL_ACCESS)
        assertEquals(badge.str("unavailable"), c.BADGE_UNAVAILABLE)
        assertEquals(fixture.str("doctorKey"), DeviceSandbox.DOCTOR_KEY)
        assertEquals(fixture.str("doctorGroup"), DeviceSandbox.DOCTOR_GROUP)
        assertEquals(fixture["maxHosts"]!!.jsonPrimitive.int, DeviceSandbox.MAX_HOSTS)
        assertEquals(c.DOCTOR_LABEL, DeviceReadiness.LABELS[DeviceSandbox.DOCTOR_KEY])
    }

    @Test
    fun `the confirms are Cancel and the verb`() {
        val off = DeviceSandbox.offPrompt()
        assertEquals(listOf("Cancel", "Allow full access"), off.actions.map { it.label })
        assertEquals(Prompts.Role.Destructive, off.actions.last().role)
        assertEquals("cancel", off.focus)
        val share = DeviceSandbox.sharePrompt("Acme")
        assertEquals("Share with Acme?", share.title)
        assertEquals(listOf("Cancel", "Share"), share.actions.map { it.label })
        assertEquals(Prompts.Role.Primary, share.actions.last().role)
        assertEquals("Sandboxed on unraid", DeviceSandbox.sessionChip("unraid"))
    }

    @Test
    fun `sandboxedCases`() {
        for (c in cases("sandboxedCases")) {
            assertEquals(c.str("name"), c.bool("expected"), DeviceSandbox.isSandboxed(c.bool("sandbox"), c.bool("treeIsOwner")))
        }
    }

    @Test
    fun `firstShareCases`() {
        for (c in cases("firstShareCases")) {
            val expected = c["expected"]!!.jsonObject
            assertEquals(
                c.str("name"),
                DeviceSandbox.ShareState(sandbox = expected.bool("sandbox"), decided = expected.bool("decided")),
                DeviceSandbox.afterShare(c.bool("decided"), c.bool("sandbox"), c.bool("adds")),
            )
        }
    }

    @Test
    fun `toggleCases`() {
        for (c in cases("toggleCases")) {
            assertEquals(c.str("name"), c.bool("expected"), DeviceSandbox.mayToggleSandbox(c.str("caller"), c.bool("sandbox")))
        }
    }

    @Test
    fun `hostCases`() {
        for (c in cases("hostCases")) {
            val host = c.str("host")
            val stored = DeviceSandbox.validHost(host)
            if (c.bool("expected")) {
                assertEquals(c.str("name"), c.strOrNull("stored") ?: host, stored)
            } else {
                assertNull(c.str("name"), stored)
            }
        }
    }

    @Test
    fun `addressCases`() {
        for (c in cases("addressCases")) {
            val resolved = c["resolved"]!!.jsonObject.mapValues { (_, v) -> v.jsonArray.map { it.jsonPrimitive.content } }
            assertEquals(
                c.str("name"),
                c.bool("expected"),
                DeviceSandbox.hostAllowed(c.str("ip"), c["port"]!!.jsonPrimitive.int, c.strings("hosts"), resolved),
            )
        }
    }

    @Test
    fun `availableCases`() {
        for (c in cases("availableCases")) {
            assertEquals(c.str("name"), c.bool("expected"), DeviceSandbox.sandboxAvailable(c.str("platform"), c.strOrNull("doctor")))
        }
    }

    @Test
    fun `startCases`() {
        for (c in cases("startCases")) {
            assertEquals(
                c.str("name"),
                c.str("expected"),
                DeviceSandbox.sandboxStart(c.bool("sandbox"), c.bool("treeIsOwner"), c.bool("available")),
            )
        }
    }

    @Test
    fun `computerUseCases`() {
        for (c in cases("computerUseCases")) {
            assertEquals(c.str("name"), c.bool("expected"), DeviceSandbox.sandboxComputerUse(c.bool("sandboxed"), c.bool("asked")))
        }
    }

    @Test
    fun `badgeCases`() {
        for (c in cases("badgeCases")) {
            val badge = DeviceSandbox.sandboxBadge(c.bool("shared"), c.bool("sandbox"), c.bool("available"))
            assertEquals(c.str("name"), c.strOrNull("expected"), badge?.kind)
            assertEquals(c.str("name"), c.strOrNull("tone"), badge?.tone)
        }
    }

    @Test
    fun `a device row's badge reads its share, switch, platform and doctor`() {
        val ok = DeviceDoctor(items = listOf(DeviceDoctorItem(key = DeviceSandbox.DOCTOR_KEY, group = DeviceSandbox.DOCTOR_GROUP, state = "ok")))
        val base = SteerDevice(deviceId = "d", platform = "linux", sandbox = true, doctor = ok)
        assertNull(DeviceSandbox.badge(base))
        assertEquals(DeviceSandbox.BADGE_SANDBOXED, DeviceSandbox.badge(base.copy(sharedTeamIds = listOf("t")))?.kind)
        // A teammate's row is shared by definition.
        assertEquals(DeviceSandbox.BADGE_SANDBOXED, DeviceSandbox.badge(base.copy(owner = DeviceOwner(id = "u", name = "Jonas")))?.kind)
        assertEquals(DeviceSandbox.BADGE_UNAVAILABLE, DeviceSandbox.badge(base.copy(sharedTeamIds = listOf("t"), platform = "macos"))?.kind)
        assertEquals(DeviceSandbox.BADGE_FULL_ACCESS, DeviceSandbox.badge(base.copy(sharedTeamIds = listOf("t"), sandbox = false))?.kind)
    }

    @Test
    fun `the hosts field stores each entry normalised, once, and flags a refusal`() {
        val next = DeviceSandbox.hostsFrom(listOf("NAS.Home:443", "nas.home:443", "127.0.0.1:22", "registry.lan:5000"))
        assertEquals(listOf("nas.home:443", "registry.lan:5000"), next.hosts)
        assertTrue(next.refused)
        assertFalse(DeviceSandbox.hostsFrom(listOf("registry.lan:5000")).refused)
        assertEquals(DeviceSandbox.MAX_HOSTS, DeviceSandbox.hostsFrom((1..40).map { "h$it.lan:80" }).hosts.size)
    }

    @Test
    fun `the first share asks only while nothing was decided`() {
        assertTrue(DeviceSandbox.shareNeedsConfirm(emptyList(), sandbox = false, shared = true))
        assertFalse(DeviceSandbox.shareNeedsConfirm(listOf("t"), sandbox = false, shared = true))
        assertFalse(DeviceSandbox.shareNeedsConfirm(emptyList(), sandbox = true, shared = true))
        assertFalse(DeviceSandbox.shareNeedsConfirm(emptyList(), sandbox = false, shared = false))
    }
}
