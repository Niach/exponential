package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * #EXP-2305: [DeviceSharing] replays packages/domain-contract/fixtures/
 * device-sharing.json (every case list and the copy) like web, desktop and
 * iOS do.
 */
class DeviceSharingTest {
    private val fixture = Json.parseToJsonElement(contractFixtureJson("device-sharing.json")).jsonObject

    private fun cases(key: String): List<JsonObject> = fixture[key]!!.jsonArray.map { it.jsonObject }
    private fun JsonObject.str(key: String) = this[key]!!.jsonPrimitive.content
    private fun JsonObject.strOrNull(key: String) = (this[key] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.contentOrNull
    private fun JsonObject.bool(key: String) = this[key]!!.jsonPrimitive.boolean
    private fun JsonObject.strings(key: String) = this[key]!!.jsonArray.map { it.jsonPrimitive.content }
    private fun JsonObject.stringsOrNull(key: String) = (this[key] as? JsonArray)?.map { it.jsonPrimitive.content }
    private fun JsonObject.input() = this["input"]!!.jsonObject

    private val teams = fixture["world"]!!.jsonObject["teams"]!!.jsonArray.map {
        val o = it.jsonObject
        DeviceSharing.Team(o.str("id"), o.str("name"), o.strOrNull("image"))
    }

    @Test
    fun `the copy and the test ids are the fixture's`() {
        val copy = fixture["copy"]!!.jsonObject
        val c = DeviceSharing.Copy
        assertEquals(copy.str("section"), c.SECTION)
        assertEquals(copy["sessions"]!!.jsonObject.str("label"), c.SESSIONS_LABEL)
        assertEquals(copy["sessions"]!!.jsonObject.str("description"), c.SESSIONS_DESCRIPTION)
        assertEquals(copy["ci"]!!.jsonObject.str("label"), c.CI_LABEL)
        assertEquals(copy["ci"]!!.jsonObject.str("description"), c.CI_DESCRIPTION)
        assertEquals(copy["assistants"]!!.jsonObject.str("description"), c.ASSISTANTS_DESCRIPTION)
        assertEquals(copy.str("noTeams"), c.NO_TEAMS)
        assertEquals(copy.str("none"), c.NONE)
        assertEquals(copy.str("all"), c.ALL)
        assertEquals(setOf("section", "sessions", "ci", "assistants", "noTeams", "none", "all"), copy.keys)
        val ids = fixture["testIds"]!!.jsonObject
        assertEquals(ids.str("section"), DeviceSharing.TestIds.SECTION)
        for (row in DeviceSharing.Row.entries) assertEquals(ids.str(row.wire), DeviceSharing.TestIds.row(row))
    }

    @Test
    fun sectionCases() {
        for (case in cases("sectionCases")) {
            val expected = when (case.str("expect")) {
                "hidden" -> DeviceSharing.Section.Hidden
                "noTeams" -> DeviceSharing.Section.NoTeams
                else -> DeviceSharing.Section.Rows
            }
            assertEquals(case.str("name"), expected, DeviceSharing.section(case.bool("mine"), case["teams"]!!.jsonPrimitive.content.toInt()))
        }
    }

    @Test
    fun rowCases() {
        for (case in cases("rowCases")) {
            val input = case.input()
            val rows = DeviceSharing.rows(
                kind = input.strOrNull("kind"),
                platform = input.strOrNull("platform"),
                sharedTeamIds = input.strings("sharedTeamIds"),
                runnerTeamIds = input.stringsOrNull("runnerTeamIds").orEmpty(),
                assistantsDisabled = input.strOrNull("assistantsDisabled"),
                teamIds = input.stringsOrNull("teamIds"),
            )
            val expected = case["expect"]!!.jsonArray.map {
                val o = it.jsonObject
                DeviceSharing.RowState(
                    DeviceSharing.Row.of(o.str("id")),
                    o.bool("disabled"),
                    o.strOrNull("description"),
                    o.stringsOrNull("options"),
                )
            }
            assertEquals(case.str("name"), expected, rows)
        }
    }

    @Test
    fun `rows keep the viewer's team order for assistants`() {
        val rows = DeviceSharing.rows("server", "linux", listOf("t3", "t1"), assistantsDisabled = null, teamIds = listOf("t1", "t2", "t3"))
        assertEquals(listOf("t1", "t3"), rows.last().options)
    }

    @Test
    fun selectCases() {
        for (case in cases("selectCases")) {
            val input = case.input()
            val props = DeviceSharing.selectProps(
                row = DeviceSharing.Row.of(input.str("row")),
                teams = teams,
                teamIds = input.strings("teamIds"),
                options = input.stringsOrNull("options"),
                disabled = input.bool("disabled"),
            )
            assertEquals(case.str("name"), case["expect"]!!.jsonObject, props)
        }
    }

    @Test
    fun changeCases() {
        for (case in cases("changeCases")) {
            val value = case.input()["value"]!!
            val got = if (value is JsonArray) DeviceSharing.change(teams, value.map { it.jsonPrimitive.content })
            else DeviceSharing.change(teams, value.jsonPrimitive.content)
            assertEquals(case.str("name"), case.strings("expect"), got)
        }
    }

    @Test
    fun labelCases() {
        for (case in cases("labelCases")) {
            assertEquals(case.str("name"), case.str("expect"), DeviceSharing.label(teams, case.input().strings("teamIds")))
        }
    }

    @Test
    fun namesCases() {
        for (case in cases("namesCases")) {
            assertEquals(case.str("name"), case.str("expect"), DeviceSharing.names(case.strings("names")))
        }
    }

    private fun DeviceSharing.Confirm.wire(): JsonObject = when (this) {
        is DeviceSharing.Confirm.Share -> buildJsonObject { put("kind", "share"); put("team", team) }
        is DeviceSharing.Confirm.Unshare -> buildJsonObject { put("kind", "unshare"); put("team", team) }
        DeviceSharing.Confirm.OptIn -> buildJsonObject { put("kind", "optIn") }
    }

    @Test
    fun confirmCases() {
        for (case in cases("confirmCases")) {
            val input = case.input()
            val asks = DeviceSharing.confirms(
                row = DeviceSharing.Row.of(input.str("row")),
                prev = input.strings("prev"),
                next = input.strings("next"),
                sharedTeamIds = input.strings("sharedTeamIds"),
                sandbox = input.bool("sandbox"),
                teams = teams,
            )
            assertEquals(case.str("name"), case["expect"]!!.jsonArray.map { it.jsonObject }, asks.map { it.wire() })
        }
    }

    @Test
    fun `writes go removals first`() {
        assertEquals(listOf("t1" to false, "t2" to true), DeviceSharing.writes(listOf("t1"), listOf("t2")))
    }

    @Test
    fun pickupCases() {
        for (case in cases("pickupCases")) {
            val input = case.input()
            val expect = case["expect"]!!.jsonObject
            assertEquals(
                case.str("name"),
                DeviceSharing.Pickup(expect.bool("allowed"), expect.bool("sandboxed")),
                DeviceSharing.pickup(input.bool("owner"), input.str("teamId"), input.strings("sharedTeamIds")),
            )
        }
    }

    @Test
    fun dispatchCases() {
        for (case in cases("dispatchCases")) {
            val input = case.input()
            assertEquals(case.str("name"), case.bool("expect"), DeviceSharing.runnerServes(input.strings("runnerTeamIds"), input.str("teamId")))
        }
    }

    @Test
    fun `the unshare prompt fills the picker's label`() {
        val prompt = Prompts.UnshareDevice.prompt(DeviceSharing.label(teams, listOf("t1", "t2")))
        assertEquals("Stop sharing with \"Exponential +1\"?", prompt.title)
    }
}
