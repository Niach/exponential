package com.exponential.app.domain

import com.exponential.app.domain.GenuiModel.toJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2524: [GenuiModel] replays `fixtures/genui-model.json` — every
 * `cases` view, `clampCases` clamp and `signedInCases` login equals its
 * `expect` exactly (nulls kept), and the cap, hosted list, copy and testIds
 * are the fixture's.
 */
class GenuiModelTest {

    private val fixture: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("genui-model.json")).jsonObject }

    private fun JsonObject.obj(key: String) = getValue(key).jsonObject
    private fun JsonObject.str(key: String) = getValue(key).jsonPrimitive.content
    private fun JsonObject.bool(key: String) = getValue(key).jsonPrimitive.boolean
    private fun JsonObject.optStr(key: String) = (this[key] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.contentOrNull

    private fun settings(o: JsonObject) = GenuiModel.Settings(o.optStr("genuiModel"), o.optStr("genuiFallback"))

    private fun cases(key: String) = fixture.getValue(key).jsonArray.map { it.jsonObject }

    @Test
    fun `every view case matches the fixture`() {
        val cases = cases("cases")
        assertTrue(cases.size >= 13)
        for (case in cases) {
            val c = case.obj("ctx")
            val models = c.getValue("models")
            val report = if (models is JsonNull) null else DeviceModels.fromJson(models.jsonObject).also { assertNotNull(case.str("name"), it) }
            val ctx = GenuiModel.Context(
                settings = settings(c.obj("settings")),
                models = report,
                claudeSignedIn = c.bool("claudeSignedIn"),
                local = c.bool("local"),
                owner = c.bool("owner"),
                online = c.bool("online"),
                capable = c.bool("capable"),
                device = c.str("device"),
                peers = fixturePeers(c),
            )
            assertEquals(case.str("name"), case.getValue("expect"), GenuiModel.view(ctx).toJson())
        }
    }

    @Test
    fun `every clamp case matches the fixture`() {
        val cases = cases("clampCases")
        assertTrue(cases.size >= 6)
        for (case in cases) {
            assertEquals(case.str("name"), case.getValue("expect"), GenuiModel.clamp(settings(case.obj("input"))).toJson())
        }
        // A trailing newline is not a well-formed local id (JS `$` semantics).
        assertEquals(GenuiModel.Settings(), GenuiModel.clamp(GenuiModel.Settings(genuiModel = "local:ui\n")))
    }

    @Test
    fun `every signed-in case matches the fixture, raw and decoded`() {
        val cases = cases("signedInCases")
        assertTrue(cases.size >= 5)
        for (case in cases) {
            val raw = case.getValue("agentAccounts")
            val expect = case.bool("expect")
            assertEquals(case.str("name"), expect, GenuiModel.claudeSignedIn(raw))
            // The synced row's path: the jsonb text through the shared decoder.
            val decoded = parseAgentAccounts(if (raw is JsonNull) null else raw.toString())
            assertEquals(case.str("name") + " (decoded)", expect, GenuiModel.claudeSignedIn(decoded))
        }
    }

    @Test
    fun `cap, hosted, copy and testIds are the fixture's`() {
        assertEquals(fixture.str("cap"), GenuiModel.CAP)
        assertEquals(fixture.str("icon"), GenuiModel.ICON)
        assertEquals(fixture.str("off"), GenuiModel.OFF)
        assertEquals(fixture.str("localPrefix"), GenuiModel.LOCAL_PREFIX)
        assertEquals(fixture.str("localIdPattern"), GenuiModel.LOCAL_ID_PATTERN)
        assertEquals(fixture.str("fallbackDefault"), GenuiModel.FALLBACK_DEFAULT)
        assertEquals(fixture.str("localDefault"), GenuiModel.LOCAL_DEFAULT)
        assertEquals(
            fixture.getValue("hosted").jsonArray.map { GenuiModel.Hosted(it.jsonObject.str("value"), it.jsonObject.str("label")) },
            GenuiModel.HOSTED,
        )
        val copy = fixture.obj("copy")
        val c = GenuiModel.Copy
        assertEquals(copy.str("title"), c.TITLE)
        assertEquals(copy.str("model"), c.MODEL)
        assertEquals(copy.str("off"), c.OFF)
        assertEquals(copy.str("local"), c.LOCAL)
        assertEquals(copy.str("fallback"), c.FALLBACK)
        assertEquals(copy.str("fallbackSubtitle"), c.FALLBACK_SUBTITLE)
        val reasons = copy.obj("reasons")
        assertEquals(setOf("noLogin", "notDownloaded"), reasons.keys)
        assertEquals(reasons.str("noLogin"), c.REASON_NO_LOGIN)
        assertEquals(reasons.str("notDownloaded"), c.REASON_NOT_DOWNLOADED)
        val notices = copy.obj("notices")
        fun notice(o: JsonObject) = GenuiModel.NoticeCopy(o.str("type"), o.str("title"), o.str("message"))
        assertEquals(setOf("readOnly", "update", "offline"), notices.keys)
        assertEquals(notice(notices.obj("readOnly")), c.NOTICE_READ_ONLY)
        assertEquals(notice(notices.obj("update")), c.NOTICE_UPDATE)
        assertEquals(notice(notices.obj("offline")), c.NOTICE_OFFLINE)
        val ids = fixture.obj("testIds")
        assertEquals(setOf("section", "model", "fallback", "notice"), ids.keys)
        assertEquals(ids.str("section"), GenuiModel.TestIds.SECTION)
        assertEquals(ids.str("model"), GenuiModel.TestIds.MODEL)
        assertEquals(ids.str("fallback"), GenuiModel.TestIds.FALLBACK)
        assertEquals(ids.str("notice"), GenuiModel.TestIds.NOTICE)
    }
}
