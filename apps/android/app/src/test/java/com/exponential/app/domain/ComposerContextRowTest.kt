package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

// #EXP-2668: the composer context row, replayed off `composer-context-row.json`
// (TS `composer-context-row.test.ts`, same case names).
class ComposerContextRowTest {
    private val fixture: JsonObject by lazy {
        Json.parseToJsonElement(contractFixtureJson("composer-context-row.json")).jsonObject
    }

    private fun JsonObject.str(key: String): String? =
        this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    @Test
    fun `copy, ids and search are the fixture's`() {
        val copy = fixture.getValue("copy").jsonObject
        assertEquals(copy.str("teamTitle"), ComposerContextRow.COPY_TEAM_TITLE)
        assertEquals(copy.str("deviceTitle"), ComposerContextRow.COPY_DEVICE_TITLE)
        assertEquals(copy.str("accountTitle"), ComposerContextRow.COPY_ACCOUNT_TITLE)
        assertEquals(copy.str("noDevice"), ComposerContextRow.COPY_NO_DEVICE)
        assertEquals(copy.str("chooseDevice"), ComposerContextRow.COPY_CHOOSE_DEVICE)
        assertEquals(copy.str("chooseAccount"), ComposerContextRow.COPY_CHOOSE_ACCOUNT)
        assertEquals(copy.str("designTitle"), ComposerContextRow.COPY_DESIGN_TITLE)
        assertEquals(fixture.getValue("searchFrom").jsonPrimitive.int, ComposerContextRow.SEARCH_FROM)
        val ids = fixture.getValue("testIds").jsonObject
        assertEquals(ids.str("row"), ComposerContextRow.TEST_ID_ROW)
        assertEquals(ids.str("start"), ComposerContextRow.TEST_ID_START)
        assertEquals(ids.str("device"), ComposerContextRow.TEST_ID_DEVICE)
        assertEquals(ids.str("account"), ComposerContextRow.TEST_ID_ACCOUNT)
        assertEquals(ids.str("design"), ComposerContextRow.TEST_ID_DESIGN)
        val values = fixture.getValue("values").jsonObject
        assertEquals(
            values.getValue("start").jsonArray.mapNotNull { it.takeUnless { v -> v is JsonNull }?.jsonPrimitive?.content },
            ComposerContextRow.Start.entries.map { it.wire },
        )
        assertEquals(values.getValue("device").jsonArray.map { it.jsonPrimitive.content }, ComposerContextRow.Device.entries.map { it.wire })
        // #EXP-2746: null = no account value (a phone's `local` agent).
        assertEquals(
            values.getValue("account").jsonArray.map { it.takeUnless { v -> v is JsonNull }?.jsonPrimitive?.content },
            ComposerContextRow.Account.entries.map { it.wire } + null,
        )
    }

    @Test
    fun `contextRow cases match the fixture`() {
        val cases = fixture.getValue("cases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        // #EXP-2746: the phone cases are replayed too.
        assertTrue(cases.any { it.getValue("input").jsonObject["local"]?.jsonPrimitive?.boolean == true })
        for (case in cases) {
            val input = case.getValue("input").jsonObject
            fun b(key: String) = input[key]?.jsonPrimitive?.boolean ?: false
            val row = ComposerContextRow.contextRow(
                ComposerContextRow.Input(
                    surface = ComposerContextRow.Surface.entries.single { it.wire == input.str("surface") },
                    recipient = input.str("recipient")?.let { r -> ComposerContextRow.Recipient.entries.single { it.wire == r } },
                    multiTeam = b("multiTeam"),
                    teamsPick = b("teamsPick"),
                    editor = b("editor"),
                    live = b("live"),
                    canSteer = b("canSteer"),
                    deviceOnline = b("deviceOnline"),
                    local = b("local"),
                ),
            )
            val expected = case.getValue("expected").jsonObject
            val name = case.str("name")
            assertEquals(name, expected.str("start"), row.start?.wire)
            assertEquals(name, expected.str("device"), row.device.wire)
            assertEquals(name, expected.str("account"), row.account?.wire)
        }
    }
}
