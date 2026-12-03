package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2305: [DeviceSharing] replays packages/domain-contract/fixtures/
 * device-sharing.json (every case list and the copy) like web, desktop and
 * iOS do.
 */
class DeviceSharingTest {
    private val fixture = Json.parseToJsonElement(contractFixtureJson("device-sharing.json")).jsonObject

    private fun cases(key: String): List<JsonObject> =
        fixture.getValue(key).jsonArray.map { it.jsonObject }.also { assertTrue(key, it.isNotEmpty()) }
    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeUnless { it is JsonNull }?.contentOrNull
    private fun JsonObject.bool(key: String) = getValue(key).jsonPrimitive.boolean
    private fun JsonObject.strings(key: String) = getValue(key).jsonArray.map { it.jsonPrimitive.content }
    private fun json(values: List<String>): JsonElement = JsonArray(values.map(::JsonPrimitive))

    private val teams = fixture.getValue("world").jsonObject.getValue("teams").jsonArray.map {
        val t = it.jsonObject
        ScopePicker.Team(t.str("id")!!, t.str("name")!!)
    }

    @Test
    fun `the copy and the test ids are the fixture's`() {
        val copy = fixture.getValue("copy").jsonObject
        val c = DeviceSharing.Copy
        assertEquals(copy.str("section"), c.SECTION)
        assertEquals(copy.getValue("sessions").jsonObject.str("label"), c.SESSIONS_LABEL)
        assertEquals(copy.getValue("sessions").jsonObject.str("description"), c.SESSIONS_DESCRIPTION)
        assertEquals(copy.getValue("ci").jsonObject.str("label"), c.CI_LABEL)
        assertEquals(copy.getValue("ci").jsonObject.str("description"), c.CI_DESCRIPTION)
        assertEquals(copy.getValue("assistants").jsonObject.str("description"), c.ASSISTANTS_DESCRIPTION)
        assertEquals(copy.str("noTeams"), c.NO_TEAMS)
        assertEquals(setOf("section", "sessions", "ci", "assistants", "noTeams"), copy.keys)
        val ids = fixture.getValue("testIds").jsonObject
        assertEquals(ids.str("section"), DeviceSharing.TestIds.SECTION)
        for (row in DeviceSharing.RowId.entries) assertEquals(ids.str(row.wire), DeviceSharing.TestIds.of(row))
        // Members' Assistants reads member-space.json's opt-in label.
        assertEquals(MemberSpace.Copy.OPT_IN, DeviceSharing.label(DeviceSharing.RowId.Assistants))
    }

    @Test
    fun `sectionCases match the fixture`() {
        for (case in cases("sectionCases")) {
            val got = DeviceSharing.deviceTeamsSection(case.bool("mine"), case.getValue("teams").jsonPrimitive.int)
            assertEquals(case.str("name"), case.str("expect"), got.wire)
        }
    }

    @Test
    fun `rowCases match the fixture`() {
        for (case in cases("rowCases")) {
            val input = case.getValue("input").jsonObject
            val rows = DeviceSharing.deviceTeamRows(
                kind = input.str("kind"),
                platform = input.str("platform"),
                sharedTeamIds = input.strings("sharedTeamIds"),
                assistantsDisabled = input.str("assistantsDisabled"),
            )
            val got = JsonArray(
                rows.map { row ->
                    JsonObject(
                        buildMap {
                            put("id", JsonPrimitive(row.id.wire))
                            put("disabled", JsonPrimitive(row.disabled))
                            row.description?.let { put("description", JsonPrimitive(it)) }
                            row.options?.let { put("options", json(it)) }
                        },
                    )
                },
            )
            assertEquals(case.str("name"), case.getValue("expect"), got)
        }
    }

    @Test
    fun `rows narrow the assistants options to the viewer's teams`() {
        val rows = DeviceSharing.deviceTeamRows("server", "linux", listOf("t3", "gone", "t1"), null, teamIds = listOf("t1", "t2", "t3"))
        assertEquals(listOf("t1", "t3"), rows.last().options)
        val none = DeviceSharing.deviceTeamRows("server", "linux", listOf("gone"), null, teamIds = listOf("t1"))
        assertEquals(listOf(DeviceSharing.RowId.Sessions, DeviceSharing.RowId.Ci), none.map { it.id })
    }

    @Test
    fun `confirmCases match the fixture`() {
        for (case in cases("confirmCases")) {
            val input = case.getValue("input").jsonObject
            val got = DeviceSharing.deviceTeamsConfirm(
                row = DeviceSharing.RowId.entries.first { it.wire == input.str("row") },
                prev = input.strings("prev"),
                next = input.strings("next"),
                sharedTeamIds = input.strings("sharedTeamIds"),
                sandbox = input.bool("sandbox"),
                teams = teams,
            ).map {
                when (it) {
                    is DeviceSharing.Confirm.Share -> JsonObject(mapOf("kind" to JsonPrimitive("share"), "team" to JsonPrimitive(it.team)))
                    is DeviceSharing.Confirm.Unshare -> JsonObject(mapOf("kind" to JsonPrimitive("unshare"), "team" to JsonPrimitive(it.team)))
                    DeviceSharing.Confirm.OptIn -> JsonObject(mapOf("kind" to JsonPrimitive("optIn")))
                }
            }
            assertEquals(case.str("name"), case.getValue("expect"), JsonArray(got))
        }
    }

    @Test
    fun `pickupCases match the fixture`() {
        for (case in cases("pickupCases")) {
            val input = case.getValue("input").jsonObject
            val got = DeviceSharing.devicePickup(input.bool("owner"), input.str("teamId")!!, input.strings("sharedTeamIds"))
            val expect = case.getValue("expect").jsonObject
            assertEquals(case.str("name"), DeviceSharing.Pickup(expect.bool("allowed"), expect.bool("sandboxed")), got)
        }
    }

    @Test
    fun `dispatchCases match the fixture`() {
        for (case in cases("dispatchCases")) {
            val input = case.getValue("input").jsonObject
            val got = DeviceSharing.runnerServes(input.strings("runnerTeamIds"), input.str("teamId")!!)
            assertEquals(case.str("name"), case.getValue("expect").jsonPrimitive.boolean, got)
        }
    }

    @Test
    fun `orderCases match the fixture`() {
        for (case in cases("orderCases")) {
            val input = case.getValue("teams").jsonArray.map {
                val t = it.jsonObject
                ScopePicker.Team(t.str("id")!!, t.str("name")!!)
            }
            assertEquals(case.str("name"), case.strings("expect"), DeviceSharing.deviceTeamOrder(input).map { it.id })
        }
    }

    @Test
    fun `the unshare prompt is prompts json's`() {
        assertEquals("unshare-device", Prompts.UnshareDevice.spec.id)
    }
}
