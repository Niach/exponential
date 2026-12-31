package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.double
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2976: `appearance.json` replays here (TS `appearance.test.ts`, desktop `domain::appearance`). */
class AppearanceTest {
    private val fixture: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("appearance.json")).jsonObject }

    private fun JsonObject.str(key: String): String? = getValue(key).jsonPrimitive.contentOrNull

    private fun cases(key: String) = fixture.getValue(key).jsonArray.map { it.jsonObject }.also { assertTrue(key, it.isNotEmpty()) }

    @Test
    fun theSettingIsTheContracts() {
        assertEquals(Appearance.STORAGE_KEY, fixture.str("storageKey"))
        assertEquals(Appearance.LABEL, fixture.str("label"))
        assertEquals(cases("options").map { it.str("value") to it.str("label") }, Appearance.entries.map { it.value to it.label })
        assertEquals(Appearance.parse(null).value, fixture.str("default"))
        assertEquals(Appearance.AVAILABLE, fixture.getValue("available").jsonObject.getValue("android").jsonPrimitive.boolean)
        val ids = fixture.getValue("testIds").jsonObject
        assertEquals(Appearance.ROW_TAG, ids.str("row"))
        val ink = fixture.getValue("ink").jsonObject
        assertEquals(Appearance.INK_CONTRAST, ink.getValue("contrast").jsonPrimitive.double, 0.0)
        assertEquals(Appearance.INK_STEP_PERCENT, ink.getValue("stepPercent").jsonPrimitive.int)
        val near = ink.getValue("nearWhite").jsonObject
        assertEquals(Appearance.NEAR_WHITE_MIN, near.getValue("min").jsonPrimitive.int)
        assertEquals(Appearance.NEAR_WHITE_SPREAD, near.getValue("spread").jsonPrimitive.int)
    }

    @Test
    fun theStoredChoiceAndTheSystemNameTheMode() {
        for (case in cases("modeCases")) {
            val choice = Appearance.parse(case.str("stored"))
            assertEquals("$case", case.str("choice"), choice.value)
            val light = choice.isLight(case.getValue("systemDark").jsonPrimitive.boolean)
            assertEquals("$case", case.str("mode"), if (light) "light" else "dark")
        }
    }

    @Test
    fun aStoredColourReadsOnWhite() {
        for (case in cases("inkCases")) {
            assertEquals("$case", case.str("light"), Appearance.inkOnLight(case.str("hex")!!))
        }
    }
}
